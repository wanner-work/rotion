//! Gallery view: a responsive grid of cards, each with a cover (`gallery_cover`) and the
//! view's visible `gallery_properties` under the page title.
//!
//! Cards sit in the shared tinted frame like the table's rows do in its card: one frame
//! holds the grid of white cards, followed by "+ New page".

use super::chrome::{self, ViewCtx};
use super::Column;
use crate::state::AppState;
use notion_editor::HostImage;
use notion_ui::{Pal, TextStyles as T, icons};
use rune::{El, SurfaceFit, col, el, row, text};
use serde_json::Value;

/// Minimum card width per `gallery_card_size` (Notion's small/medium/large cards).
/// Medium fits four columns in the page column; large fits three.
const CARD_MIN_SMALL: f32 = 172.0;
const CARD_MIN_MEDIUM: f32 = 230.0;
const CARD_MIN_LARGE: f32 = 300.0;
/// Gutter between cards, both across and down (Notion's 16 pt gallery gutter).
const GRID_GAP: f32 = 16.0;
/// Cover height per `gallery_cover_size`.
const COVER_SMALL: f32 = 112.0;
const COVER_MEDIUM: f32 = 160.0;
const COVER_LARGE: f32 = 200.0;
/// Inner padding of the card body.
const CARD_PAD_X: f32 = 12.0;
const CARD_PAD_TOP: f32 = 10.0;
const CARD_PAD_BOTTOM: f32 = 12.0;
const TITLE_GAP: f32 = 8.0;
const PROP_GAP: f32 = 6.0;
const TITLE_ICON: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CardSize {
    Small,
    Medium,
    Large,
}

impl CardSize {
    fn from_format(format: &Value) -> Self {
        match format["gallery_card_size"]
            .as_str()
            .or_else(|| format["gallery_cover_size"].as_str())
            .unwrap_or("medium")
        {
            "small" => Self::Small,
            "large" => Self::Large,
            _ => Self::Medium,
        }
    }

    fn min_width(self) -> f32 {
        match self {
            Self::Small => CARD_MIN_SMALL,
            Self::Medium => CARD_MIN_MEDIUM,
            Self::Large => CARD_MIN_LARGE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CoverSize {
    Small,
    Medium,
    Large,
}

impl CoverSize {
    fn from_format(format: &Value) -> Self {
        match format["gallery_cover_size"]
            .as_str()
            .or_else(|| format["gallery_card_size"].as_str())
            .unwrap_or("medium")
        {
            "small" => Self::Small,
            "large" => Self::Large,
            _ => Self::Medium,
        }
    }

    fn height(self) -> f32 {
        match self {
            Self::Small => COVER_SMALL,
            Self::Medium => COVER_MEDIUM,
            Self::Large => COVER_LARGE,
        }
    }
}

/// Where a card's cover comes from (`format.gallery_cover`).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Cover {
    /// No cover area at all.
    None,
    /// The page's own `format.page_cover`.
    PageCover,
    /// The first image block in the page's content.
    PageContent,
    /// The image in one of the page's properties.
    Property(String),
}

impl Cover {
    fn from_format(format: &Value) -> Self {
        let spec = &format["gallery_cover"];
        match spec["type"].as_str().unwrap_or("none") {
            "page_cover" => Self::PageCover,
            "page_content" => Self::PageContent,
            "property" => match spec["property"].as_str() {
                Some(property) if !property.is_empty() => Self::Property(property.to_owned()),
                _ => Self::None,
            },
            _ => Self::None,
        }
    }

    /// The image source of this row's cover, normalized to what the image loader understands.
    fn source(&self, s: &AppState, block_id: &str, row_id: &str) -> Option<String> {
        match self {
            Self::None => None,
            Self::PageCover => super::row_cover(&s.records, row_id).and_then(|cover| normalize_source(&cover)),
            Self::PageContent => first_page_image(s, row_id),
            Self::Property(property) => property_source(s, block_id, row_id, property),
        }
    }

    fn has_area(&self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Notion's own image paths (`/images/page-cover/...`) live on notion.so; attachment and
/// absolute URLs are passed through for the shared image cache.
fn normalize_source(source: &str) -> Option<String> {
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

/// The first image block in a page's content, for `page_content` covers.
fn first_page_image(s: &AppState, row_id: &str) -> Option<String> {
    let page = s.records.get("block", row_id)?;
    for id in page.value["content"].as_array()? {
        let Some(block) = id.as_str().and_then(|id| s.records.get("block", id)) else { continue };
        if block.value["type"].as_str() != Some("image") {
            continue;
        }
        let format = &block.value["format"];
        let source = format["display_source"]
            .as_str()
            .or_else(|| block.value["properties"]["source"][0][0].as_str());
        if let Some(url) = source.and_then(normalize_source) {
            return Some(url);
        }
    }
    None
}

/// The image URL in one of the row's properties, for `property` covers.
fn property_source(s: &AppState, block_id: &str, row_id: &str, property: &str) -> Option<String> {
    let column = super::property_column(&s.records, block_id, property)?;
    let cell = super::cell(&s.records, row_id, &column);
    if let Some(url) = normalize_source(&cell.sort_text()) {
        return Some(url);
    }
    // Files properties keep their source on the raw property segment rather than the text.
    let raw = s.records.get("block", row_id)?;
    raw.value["properties"][&column.id]
        .as_array()?
        .iter()
        .filter_map(|segment| segment[0].as_str())
        .find_map(normalize_source)
}

/// The gallery view body: an unframed grid of cards with "+ New page" as the last card.
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let pal = ctx.pal;
    let rows = ctx.rows(s);
    let state = ctx.state(s);
    let loading = state.is_some_and(|state| state.loading) && rows.is_empty();
    let format = ctx.format(s);
    let columns = super::view_properties(&s.records, ctx.block_id, ctx.view_id, "gallery_properties");
    let size = CardSize::from_format(&format);
    let cover = Cover::from_format(&format);
    let cover_size = CoverSize::from_format(&format);
    let contain = format["gallery_cover_aspect"].as_str() == Some("contain");

    let mut inner = col().key(ctx.key("gallery-content")).w_full().gap(GRID_GAP);
    if rows.is_empty() {
        inner = inner.child(chrome::card(ctx.key("gallery-empty"), pal).w_full().child(if loading {
            chrome::loading(pal)
        } else {
            chrome::note(&icons::LAYOUT_GRID, "No pages yet", "Use New to add the first entry", pal)
        }));
    }
    let mut grid = el()
        .key(ctx.key("gallery-grid"))
        .w_full()
        .auto_fill_columns(size.min_width())
        .gap(GRID_GAP)
        .children(rows.iter().map(|row_id| {
            card(s, ctx, row_id, &columns, &cover, cover_size, contain)
        }));
    if !s.read_only() {
        grid = grid.child(new_page_card(ctx, size, cover_size, pal));
    }
    inner = inner.child(grid);
    if state.is_some_and(|state| state.has_more) {
        let busy = state.is_some_and(|state| state.loading_more);
        inner = inner.child(load_more_row(ctx, busy, pal));
    }
    let content = col()
        .key(ctx.key("gallery-frame"))
        .w_full()
        .child(inner);
    chrome::body(ctx, content, false)
}

/// One gallery card: cover on top, then icon/title and the visible properties stacked.
fn card(
    s: &AppState,
    ctx: &ViewCtx,
    row_id: &str,
    columns: &[Column],
    cover: &Cover,
    cover_size: CoverSize,
    contain: bool,
) -> El {
    let pal = ctx.pal;
    let source = cover.source(s, ctx.block_id, row_id);
    let mut card = chrome::card(ctx.key(format!("gallery-card-{row_id}")), pal)
        .w_full()
        .hover(pal.hover)
        .hover_border(pal.border_strong)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE);
    if cover.has_area() {
        card = card.child(cover_el(s, ctx, row_id, source.as_deref(), cover_size, contain));
    }

    let title = chrome::row_title(s, row_id);
    let mut title_row = row()
        .key(ctx.key(format!("gallery-title-{row_id}")))
        .w_full()
        .items_start()
        .gap(5.0);
    // Notion shows a default page icon on gallery cards without their own icon.
    title_row = title_row.child(
        row()
            .h(20.0)
            .center()
            .child(chrome::row_icon(s, row_id, TITLE_ICON, pal)),
    );
    title_row = title_row.child(
        text(title)
            .font(T::CHROME_LARGE)
            .color(pal.text)
            .max_lines(2)
            .grow(1.0)
            .shrink()
            .min_w(0.0),
    );

    let mut body = col()
        .w_full()
        .px(CARD_PAD_X)
        .pt(if cover.has_area() { CARD_PAD_TOP } else { CARD_PAD_BOTTOM })
        .pb(CARD_PAD_BOTTOM)
        .gap(TITLE_GAP)
        .child(title_row);
    let mut props = col().w_full().gap(PROP_GAP);
    let mut has_props = false;
    for column in columns {
        let Some(value) = chrome::value_el(s, row_id, column, pal) else { continue };
        props = props.child(
            col()
                .key(ctx.key(format!("gallery-prop-{row_id}-{}", column.id)))
                .w_full()
                .child(value),
        );
        has_props = true;
    }
    if has_props {
        body = body.child(props);
    }
    let card = card.child(body);
    chrome::row_menu(chrome::opens_row(card, row_id, pal), row_id, ctx.block_id)
}

/// A card's cover area. A page without a usable image keeps the quiet neutral cover block
/// like Notion; no gradients are invented. Images use the shared image-block cache.
fn cover_el(
    s: &AppState,
    ctx: &ViewCtx,
    row_id: &str,
    source: Option<&str>,
    cover_size: CoverSize,
    contain: bool,
) -> El {
    let mut cover = el()
        .key(ctx.key(format!("gallery-cover-{row_id}")))
        .w_full()
        .h(cover_size.height())
        .fill(ctx.pal.hover);
    if let Some(source) = source {
        match crate::image_blocks::editor_image(s, row_id, source, CARD_MIN_MEDIUM) {
            HostImage::Ready(image) => {
                let fit = if contain { SurfaceFit::Fit } else { SurfaceFit::Fill };
                cover = cover.pixels_fit(image.pixels(), fit);
            }
            HostImage::Loading | HostImage::Failed => {}
        }
    }
    cover
}

/// The "+ New page" tile at the end of the gallery grid.
fn new_page_card(ctx: &ViewCtx, size: CardSize, cover_size: CoverSize, pal: &'static Pal) -> El {
    let block = ctx.block_id.to_owned();
    let view = ctx.view_id.to_owned();
    let height = cover_size.height() + if size == CardSize::Small { 56.0 } else { 76.0 };
    row()
        .key(ctx.key("gallery-new-page"))
        .role("button")
        .label("New page")
        .w_full()
        .h(height)
        .center()
        .gap(6.0)
        .radius(chrome::CARD_RADIUS)
        .border(1.0, pal.border)
        .fill(pal.table_frame_bg.mix(pal.bg, 0.35))
        .hover_fill(pal.hover)
        .hover_border(pal.border_strong)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .on_press_tx(move |s: &mut AppState, tx| s.add_db_page(&block, &view, true, tx))
        .child(icons::ic(&icons::PLUS, 16.0, pal.text_muted))
        .child(text("New page").font(T::CHROME_MEDIUM).color(pal.text_muted))
}

/// The faint "Load more" row under the grid when the server has more pages.
fn load_more_row(ctx: &ViewCtx, busy: bool, pal: &'static Pal) -> El {
    let block = ctx.block_id.to_owned();
    row()
        .key(ctx.key("gallery-load-more"))
        .label("Load more")
        .h(chrome::ROW_H)
        .px(chrome::CELL_PX)
        .gap(6.0)
        .center_y()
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
        .child(text(if busy { "Loading…" } else { "Load more" }).font(T::CHROME).color(pal.text_faint))
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::Location;

    fn runtime(inline: bool) -> rune::Runtime<AppState> {
        let mut s = AppState::default();
        super::super::views_scene::install(&mut s, "gallery", inline);
        let mut rt = rune::Runtime::new(
            s,
            crate::shell::root_view,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt
    }

    fn key(inline: bool, name: &str) -> String {
        if inline { format!("db-pt:{name}") } else { name.to_owned() }
    }

    fn keys_with_prefix(rt: &rune::Runtime<AppState>, prefix: &str) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter_map(|e| e.key)
            .filter(|k| k.starts_with(prefix))
            .collect()
    }

    #[test]
    fn grid_lays_out_equal_cards_inside_one_frame() {
        for inline in [false, true] {
            let rt = runtime(inline);
            let frame = rt.presented(&key(inline, "gallery-frame")).expect("frame");
            let grid = rt.presented(&key(inline, "gallery-grid")).expect("grid");
            assert!(frame.0[2] > 0.0 && grid.0[2] > 0.0);

            let cards = keys_with_prefix(&rt, &key(inline, "gallery-card-"));
            assert_eq!(cards.len(), 10);
            let rects: Vec<[f32; 4]> = (1..=10)
                .map(|n| {
                    rt.presented(&key(inline, &format!("gallery-card-pt-{n}")))
                        .expect("card")
                        .0
                })
                .collect();
            // Every card in a row has the same width and height, separated by the 16 pt gutter;
            // the next row starts below the tallest card. Medium cards give four columns on a
            // full page and two in the inline column.
            let columns = if inline { 2 } else { 4 };
            let width = rects[0][2];
            for (i, rect) in rects.iter().enumerate() {
                let (row, col) = (i / columns, i % columns);
                assert!((rect[2] - width).abs() < 0.05, "inline={inline} card {i}: {rect:?}");
                let first_in_row = rects[row * columns];
                assert!((rect[1] - first_in_row[1]).abs() < 0.05, "row {row}");
                assert!((rect[3] - first_in_row[3]).abs() < 0.05, "row {row} equal height");
                assert!((rect[0] - (first_in_row[0] + col as f32 * (width + GRID_GAP))).abs() < 0.05);
                assert!(rect[0] >= frame.0[0] && rect[0] + rect[2] <= frame.0[0] + frame.0[2] + 0.5);
            }
            assert!((width - (grid.0[2]) / (columns as f32)).abs() <= GRID_GAP + 0.05);
            for pair in rects.windows(2).skip(columns - 1) {
                if pair[1][1] > pair[0][1] {
                    let row_height = pair[0][1] + pair[0][3];
                    assert!((pair[1][1] - row_height - GRID_GAP).abs() < 0.05);
                }
            }

            // Medium covers are 160 pt tall and span the card width.
            let cover = rt.presented(&key(inline, "gallery-cover-pt-1")).expect("cover");
            assert_eq!(cover.0[3], COVER_MEDIUM);
            assert_eq!(cover.0[2], width);

            // "+ New page" is the last card in the grid, after the ten cards.
            let new_page = rt.presented(&key(inline, "gallery-new-page")).expect("new page");
            let last = rects[9];
            let same_row = (new_page.0[1] - last[1]).abs() < 0.5;
            assert!(same_row && new_page.0[0] > last[0] || new_page.0[1] >= last[1]);
            assert!(new_page.0[0] >= frame.0[0] && new_page.0[0] + new_page.0[2] <= frame.0[0] + frame.0[2] + 0.5);
            assert!(new_page.0[1] + new_page.0[3] <= frame.0[1] + frame.0[3] + 0.5);
        }
    }

    #[test]
    fn visible_properties_are_stacked_and_hidden_ones_omitted() {
        let rt = runtime(false);
        assert!(rt.presented("gallery-prop-pt-1-f[]]").is_some());
        assert!(rt.presented("gallery-prop-pt-1-v@LW").is_some());
        for hidden in ["due~", "est~", "chk~", "url~", "txt~", "fil~", "ctm~", "[u}q"] {
            assert!(
                rt.presented(&format!("gallery-prop-pt-1-{hidden}")).is_none(),
                "{hidden} should stay hidden"
            );
        }
        // Tags wrap inside the card instead of widening it.
        assert!(rt.presented("gallery-prop-pt-5-tags").is_some());
        let texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter_map(|e| e.text)
            .collect();
        assert!(texts.iter().any(|t| t == "Team offsite"));
        assert!(texts.iter().any(|t| t == "Not started"));
        assert!(texts.iter().any(|t| t == "Low"));
    }

    #[test]
    fn card_click_opens_page_and_right_click_opens_menu() {
        let mut rt = runtime(false);
        let (x, y) = rt.find("gallery-card-pt-1").expect("card");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        let location = rt.state.tabs.active_tab().unwrap().current().unwrap().location.clone();
        assert_eq!(location, Location::Page("pt-1".into()));

        let mut rt = runtime(false);
        let (x, y) = rt.find("gallery-card-pt-2").expect("card");
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.1);
        let menu = rt.state.db_menu.as_ref().expect("row menu");
        assert_eq!(menu.page, "pt-2");
        assert_eq!(menu.block, "db-pt");
    }

    #[test]
    fn load_more_row_asks_for_next_page() {
        let mut s = AppState::default();
        super::super::views_scene::install(&mut s, "gallery", false);
        let mut rt = rune::Runtime::new(
            s,
            crate::shell::root_view,
            (1440.0, 2000.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("gallery-load-more").is_none());
        rt.update(|s, _| {
            let state = s.db.get_mut("db-pt").unwrap();
            state.has_more = true;
            state.loading_more = false;
        });
        let expected_limit = rt.state.db["db-pt"].next_limit();
        rt.frame(0.1);
        let (x, y) = rt.find("gallery-load-more").expect("load more");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.2);
        let state = &rt.state.db["db-pt"];
        assert!(state.loading_more);
        assert_eq!(state.limit, expected_limit);
    }

    #[test]
    fn cover_sizes_aspects_and_property_covers_parse() {
        assert_eq!(CardSize::from_format(&serde_json::json!({})), CardSize::Medium);
        assert_eq!(CardSize::from_format(&serde_json::json!({"gallery_cover_size": "small"})), CardSize::Small);
        assert_eq!(CardSize::from_format(&serde_json::json!({"gallery_cover_size": "large"})), CardSize::Large);
        assert_eq!(CardSize::from_format(&serde_json::json!({"gallery_card_size": "small"})), CardSize::Small);
        assert_eq!(CardSize::from_format(&serde_json::json!({"gallery_card_size": "large", "gallery_cover_size": "small"})), CardSize::Large);
        assert_eq!(CoverSize::from_format(&serde_json::json!({"gallery_card_size": "large", "gallery_cover_size": "small"})), CoverSize::Small);
        assert_eq!(CoverSize::from_format(&serde_json::json!({})), CoverSize::Medium);
        assert_eq!(
            Cover::from_format(&serde_json::json!({"gallery_cover": {"type": "page_cover"}})),
            Cover::PageCover
        );
        assert_eq!(
            Cover::from_format(&serde_json::json!({"gallery_cover": {"type": "page_content"}})),
            Cover::PageContent
        );
        assert_eq!(
            Cover::from_format(&serde_json::json!({"gallery_cover": {"type": "property", "property": "url~"}})),
            Cover::Property("url~".into())
        );
        assert_eq!(
            Cover::from_format(&serde_json::json!({"gallery_cover": {"type": "none"}})),
            Cover::None
        );
        assert_eq!(
            normalize_source("/images/page-cover/gradients_2.png").as_deref(),
            Some("https://www.notion.so/images/page-cover/gradients_2.png")
        );
        assert_eq!(
            normalize_source("https://example.com/a.png").as_deref(),
            Some("https://example.com/a.png")
        );
        assert_eq!(normalize_source("  "), None);

        let mut s = AppState::default();
        super::super::views_scene::install(&mut s, "gallery", false);
        assert_eq!(
            Cover::PageCover.source(&s, "db-pt", "pt-1").as_deref(),
            Some("https://www.notion.so/images/page-cover/gradients_4.png")
        );
        assert_eq!(Cover::PageCover.source(&s, "db-pt", "pt-2"), None);
        assert_eq!(
            Cover::Property("url~".into()).source(&s, "db-pt", "pt-8").as_deref(),
            Some("https://example.com/landing")
        );
    }

    #[test]
    fn configured_cover_image_is_used_when_decoded() {
        let mut s = AppState::default();
        super::super::views_scene::install(&mut s, "gallery", false);
        let url = "https://www.notion.so/images/page-cover/gradients_4.png";
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="18"><rect width="32" height="18" fill="#e44"/></svg>"##;
        s.images.fixture("pt-1", url, svg, CARD_MIN_MEDIUM, None);
        let picture = crate::image_blocks::editor_image(&s, "pt-1", url, CARD_MIN_MEDIUM);
        assert!(matches!(picture, HostImage::Ready(_)), "{picture:?}");
        let mut rt = rune::Runtime::new(
            s,
            crate::shell::root_view,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let cover = rt.presented("gallery-cover-pt-1").expect("cover");
        assert_eq!(cover.0[3], COVER_MEDIUM);
    }
}

