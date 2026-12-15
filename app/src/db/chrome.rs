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
use rune::{Color, El, col, row, text};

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

/// A row's title, "New page" when empty (Notion's placeholder).
pub fn row_title(s: &AppState, row_id: &str) -> String {
    let title = super::row_title(&s.records, row_id);
    if title.trim().is_empty() { "New page".to_owned() } else { title }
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

/// The row's value of one property, compact (cards, list rows, feed): pills for
/// select/status/multi-select/person, muted text for dates, a checkbox glyph, accent links.
/// None when the value is empty (cards leave empty properties out, like Notion).
pub fn value_el(s: &AppState, row_id: &str, column: &Column, pal: &'static Pal) -> Option<El> {
    let value = super::cell(&s.records, row_id, column);
    Some(match (&value, column.kind) {
        (Cell::Checkbox(checked), _) => row().gap(6.0).center_y()
            .child(icons::ic(if *checked { &icons::SQUARE_CHECK } else { &icons::SQUARE }, 14.0, if *checked { pal.accent } else { pal.text_faint }))
            .child(text(column.name.clone()).font(T::CHROME_SMALL).color(pal.text_muted).truncate()),
        (Cell::Pills(pills), _) if pills.is_empty() => return None,
        (Cell::Pills(pills), _) => row().gap(4.0).flex_wrap().children(pills.iter().map(|(label, color)| widgets::pill(pal, label, color))),
        (Cell::Url(url), _) if url.is_empty() => return None,
        (Cell::Url(url), _) => text(url.trim_start_matches("https://").trim_start_matches("http://").to_owned()).font(T::CHROME_SMALL).color(pal.text_muted).truncate(),
        (Cell::Date(date), _) if date.is_empty() => return None,
        (Cell::Date(date), _) => text(date.clone()).font(T::CHROME_SMALL).color(pal.text_muted).truncate(),
        (Cell::Number(number), _) if number.is_empty() => return None,
        (Cell::Number(number), _) => text(number.clone()).font(T::CHROME_SMALL).color(pal.text_muted).truncate(),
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
