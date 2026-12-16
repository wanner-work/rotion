//! Database views: the view tabs with the New button, then the shown view's body. Tables
//! (typed cells, local-first row interactions) live here; every other view type has its own
//! module (`board`, `gallery`, `list`, `calendar`, `timeline`, `chart`, `feed`, `map`,
//! `form`, `other`) drawing inside the same frame (see `chrome`).

use super::chrome::{CARD_INSET, CELL_PX, ROW_H, ViewCtx};
use super::{Cell, ColumnKind, ViewKind};
use crate::state::AppState;
use crate::tabs::Location;
use notion_ui::{EditorMetrics, Pal, TextStyles as T, icons, widgets};
use rune::{Color, El, col, row, text};
use serde_json::Value;

/// The whole database view for one collection_view block.
pub fn db_view(s: &AppState, block_id: &str, pal: &'static Pal) -> El {
    db_view_impl(s, block_id, pal, false)
}

/// The same database view embedded in a page: no page margins, no own scroll area.
pub fn db_view_inline(s: &AppState, block_id: &str, pal: &'static Pal) -> El {
    db_view_impl(s, block_id, pal, true)
}

fn db_view_impl(s: &AppState, block_id: &str, pal: &'static Pal, inline: bool) -> El {
    let side = if inline { 0.0 } else { EditorMetrics::SIDE_PADDING };
    // Several inline databases can share a page: keep their element keys unique.
    let kp = if inline { format!("{block_id}:") } else { String::new() };
    let state = s.db.get(block_id).cloned().unwrap_or_default();
    let views = super::view_ids(&s.records, block_id);
    let view_id = views.get(state.view_index).cloned().unwrap_or_default();
    let kind = super::view_kind(&s.records, &view_id);

    let block_owned = block_id.to_owned();
    let tabs = super::tabs::strip(s, block_id, &kp, pal);
    // Owned captures for the handlers below.
    let new_view_id = view_id.clone();
    let new_button = row()
        .key(format!("{kp}db-new"))
        .h(28.0)
        .px(10.0)
        .center_y()
        .gap(6.0)
        .radius(6.0)
        .fill(pal.accent)
        .hover(pal.accent.mix(if pal.dark { Color::WHITE } else { Color::BLACK }, 0.08))
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
            s.add_db_page(&block_owned, &new_view_id, false, tx);
        })
        .child(icons::ic(&icons::PLUS, 14.0, pal.button_text))
        .child(text("New").font(T::CHROME_MEDIUM).color(pal.button_text));

    let ctx = ViewCtx { block_id, view_id: &view_id, kind, kp: &kp, inline, side, pal };
    let body = match kind {
        ViewKind::Table | ViewKind::Other if state.grouped => super::table_groups::body(s, &ctx),
        ViewKind::Table | ViewKind::Other => table_body(s, &ctx, &state),
        ViewKind::Board => super::board::body(s, &ctx),
        ViewKind::Gallery => super::gallery::body(s, &ctx),
        ViewKind::List => super::list::body(s, &ctx),
        ViewKind::Calendar => super::calendar::body(s, &ctx),
        ViewKind::Timeline => super::timeline::body(s, &ctx),
        ViewKind::Chart => super::chart::body(s, &ctx),
        ViewKind::Feed => super::feed::body(s, &ctx),
        ViewKind::Map => super::map::body(s, &ctx),
        ViewKind::Form => super::form::body(s, &ctx),
        ViewKind::Dashboard => super::other::body(s, &ctx),
    };

    col()
        .key(format!("{kp}db-root"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            col()
                .w_full()
                .px(side)
                .pt(if inline { 0.0 } else { 16.0 })
                .pb(12.0)
                .gap(10.0)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(row().grow(1.0).min_w(0.0).child(tabs))
                        .children((!s.read_only() && kind != ViewKind::Dashboard).then_some(new_button)),
                ),
        )
        .child(body)
}

/// The table view: column header in the tinted frame, rows in the card inside it.
fn table_body(s: &AppState, ctx: &ViewCtx, state: &super::DbState) -> El {
    let (block_id, kp, inline, side, pal) = (ctx.block_id, ctx.kp, ctx.inline, ctx.side, ctx.pal);
    let view_id = ctx.view_id.to_owned();
    let columns = super::resize::columns(s, block_id, &view_id);
    let rows = super::sorted_rows(&s.records, state, block_id, &view_id);
    let row_count = rows.len();
    let loading = state.loading && row_count == 0;
    let key_block = block_id.to_owned();
    let build_block = block_id.to_owned();

    let format = super::view_format(&s.records, &view_id);
    let schema = super::schema(&s.records, block_id);
    let global_wrap = table_wraps(&format);
    let wrapped_rows = columns.iter().any(|column| property_wraps(&format, &schema, &column.id, global_wrap));
    let specs = aggregation_specs(s, &view_id, &columns);
    let footer = aggregation_footer(s, block_id, kp, &columns, &specs, &rows, None, pal);

    let header = header_row(s, kp, block_id, &view_id, &columns, pal);

    // Columns keep their widths. Inside the sideways scroller a full-width table is at least
    // as wide as the view (max-content, min-width 100%) and scrolls when the columns need more.
    let table_width = frame_width(&columns);
    let table_base = col()
        .key(format!("{kp}db-table"))
        .w_full();
    // A page-sized database fills the panel; an inline one is as tall as its rows.
    let table_base = if inline { table_base } else { table_base.grow(1.0).min_h(0.0) };
    let mut card = table_card(kp, pal)
        .child(if inline || wrapped_rows {
            // Inside a page (and its sideways scroller) the rows render directly:
            // a windowed list needs the vertical viewport as its nearest scroller.
            direct_rows(s, kp, block_id, &rows, pal)
        } else {
            col()
                .key(format!("{kp}db-rows"))
                .w_full()
                .h(row_count as f32 * ROW_H)
                .min_h(row_count as f32 * ROW_H)
                .growth(rune::GrowthSpec::default())
                .virtual_rows(
                    row_count,
                    ROW_H,
                    move |s: &AppState, index| {
                        let rows = sorted_rows_of(s, &key_block);
                        rows.get(index).cloned().unwrap_or_default().into()
                    },
                    move |s: &AppState, index| {
                        let rows = sorted_rows_of(s, &build_block);
                        let Some(row_id) = rows.get(index).cloned() else {
                            return row().w_full().h(ROW_H);
                        };
                        db_row(s, &row_id, &build_block, pal)
                    },
                )
        })
        .children(state.has_more.then(|| load_more_row(block_id, kp, state.loading_more, pal)))
        .child(table_new_page_row(kp, block_id, &view_id, pal))
        .children(loading.then(|| {
            row().w_full().py(12.0).center().child(
                text("Loading database…")
                    .font(T::CHROME)
                    .color(pal.text_faint),
            )
        }))
        .children((row_count == 0 && !loading && !state.loading).then(|| empty_state(pal)));
    if let Some(footer) = footer {
        card = card.child(footer);
    }
    // Like the editor's simple table: a tinted frame holds the header, the rows sit in a
    // rounded card inside it, split by hairlines.
    let frame = table_frame(kp, table_width, header, card, pal);
    let table_base = table_base.child(
        col()
            .w_full()
            .px(side)
            .pb(if inline { 8.0 } else { 64.0 })
            .child(frame),
    );
    if inline {
        table_base.scroll_x()
    } else {
        table_base.scroll(rune::ScrollSpec { stick_bottom: false }).scroll_xy()
    }
}

/// Minimum width of a table frame for these columns: the widths plus the card inset and the
/// frame's hairlines.
pub(super) fn frame_width(columns: &[super::Column]) -> f32 {
    columns.iter().map(|column| column.width).sum::<f32>() + 2.0 * CARD_INSET + 2.0
}

/// The table's column header cells (property names and resize handles) for a key prefix.
pub(super) fn header_cells(
    s: &AppState,
    kp: &str,
    block_id: &str,
    view_id: &str,
    columns: &[super::Column],
    pal: &'static Pal,
) -> Vec<El> {
    let schema = super::schema(&s.records, block_id);
    columns
        .iter()
        .map(|column| {
            let label = column.name.clone();
            let spec = schema.get(&column.id);
            let property_type = if is_unique_id(spec) {
                "unique_id"
            } else {
                spec.and_then(|spec| spec["type"].as_str()).unwrap_or_default()
            };
            let mut cell = row()
                .key(format!("{kp}db-col-{}", column.id))
                .w(column.width)
                .h_full()
                .px(CELL_PX)
                .gap(5.0)
                .center_y()
                .children(property_type_icon(property_type, pal))
                .child(
                    text(label)
                        .font(T::CHROME_SMALL)
                        .color(pal.text_muted)
                        .truncate(),
                );
            if !s.read_only() {
                let block = block_id.to_owned();
                let view = view_id.to_owned();
                let property = column.id.clone();
                cell = cell.child(
                    row().key(format!("{kp}db-resize-{}", column.id))
                        .pin(None, Some(0.0), Some(0.0), Some(0.0))
                        .w(8.0).justify_center()
                        .hover_group().hover_group_pointer()
                        .cursor(rune::Cursor::ResizeColumn).drag_threshold(0.0)
                        .child(row().w(2.0).h_full().fill(pal.accent).group_opacity(0.0, 1.0))
                        .on_drag(move |s: &mut AppState, event, tx| {
                            super::resize::drag(s, &block, &view, &property, event, tx);
                        }),
                );
            }
            cell
        })
        .collect()
}

/// The table's header row inside the tinted frame.
pub(super) fn header_row(
    s: &AppState,
    kp: &str,
    block_id: &str,
    view_id: &str,
    columns: &[super::Column],
    pal: &'static Pal,
) -> El {
    row()
        .key(format!("{kp}db-header"))
        .w_full()
        .h(32.0)
        .pl(CARD_INSET)
        .children(header_cells(s, kp, block_id, view_id, columns, pal))
}

/// The white card inside the frame: rows, "Load more", "+ New page" and notes.
pub(super) fn table_card(kp: &str, pal: &'static Pal) -> El {
    col()
        .key(format!("{kp}db-card"))
        .w_full()
        .radius(8.0)
        .border(1.0, pal.table_card_border)
        .fill(pal.table_card_bg)
        .shadow(1.0, 1.0, pal.table_card_shadow)
        .clip_rounded(8.0)
}

/// The tinted frame around a table: column header on top, the card inside it, inset by a hairline.
pub(super) fn table_frame(
    kp: &str,
    table_width: f32,
    header: El,
    card: El,
    pal: &'static Pal,
) -> El {
    col()
        .key(format!("{kp}db-frame"))
        .w_full().min_w(table_width)
        .radius(10.0)
        .border(1.0, pal.table_frame_border)
        .fill(pal.table_frame_bg)
        .child(header)
        .child(col().w_full().px(CARD_INSET).pb(CARD_INSET).child(card))
}

/// The rows of a table rendered directly (inline tables and grouped tables), for an explicit
/// row-id list: a windowed list needs the vertical viewport as its nearest scroller.
pub(super) fn direct_rows(
    s: &AppState,
    kp: &str,
    block_id: &str,
    rows: &[String],
    pal: &'static Pal,
) -> El {
    col()
        .key(format!("{kp}db-rows"))
        .w_full()
        .children(rows.iter().map(|row_id| db_row(s, row_id, block_id, pal)))
}

/// The faint "+ New page" row at the end of a table card.
pub(super) fn table_new_page_row(
    kp: &str,
    block_id: &str,
    view_id: &str,
    pal: &'static Pal,
) -> El {
    let block = block_id.to_owned();
    let view = view_id.to_owned();
    row().key(format!("{kp}db-new-page")).w_full().h(ROW_H).px(CELL_PX).gap(6.0).center_y()
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .focusable(true).press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .on_press_tx(move |s: &mut AppState, tx| s.add_db_page(&block, &view, true, tx))
        .child(icons::ic(&icons::PLUS, 15.0, pal.text_faint))
        .child(text("New page").font(T::CHROME).color(pal.text_faint))
}

fn sorted_rows_of(s: &AppState, block_id: &str) -> Vec<String> {
    let Some(state) = s.db.get(block_id) else { return Vec::new() };
    let views = super::view_ids(&s.records, block_id);
    let view_id = views.get(state.view_index).cloned().unwrap_or_default();
    super::sorted_rows(&s.records, state, block_id, &view_id)
}

/// One table row.
pub(super) fn db_row(s: &AppState, row_id: &str, block_id: &str, pal: &'static Pal) -> El {
    let views = super::view_ids(&s.records, block_id);
    let Some(state) = s.db.get(block_id) else { return row().w_full().h(ROW_H) };
    let view_id = views.get(state.view_index).cloned().unwrap_or_default();
    let columns = super::resize::columns(s, block_id, &view_id);
    let format = super::view_format(&s.records, &view_id);
    let schema = super::schema(&s.records, block_id);
    let global_wrap = table_wraps(&format);
    let wraps: Vec<bool> = columns
        .iter()
        .map(|column| property_wraps(&format, &schema, &column.id, global_wrap))
        .collect();
    let any_wrap = wraps.iter().any(|wrap| *wrap);
    let owned = row_id.to_owned(); let menu_block = block_id.to_owned();
    let active = s.db_menu.as_ref().is_some_and(|m| m.page == row_id);
    // Rows split by hairlines; the whole row lights up faintly on hover, the clickable cell
    // under the pointer a bit more, edge to edge like a spreadsheet cell.
    let line = row()
        .key(format!("db-row-{row_id}"))
        .hover_group()
        .w_full();
    let line = if any_wrap { line.min_h(ROW_H).items_center() } else { line.h(ROW_H).center_y() };
    line
        .border_sides([0.0, 0.0, 1.0, 0.0], pal.table_row_divider)
        .fill(if active { pal.hover } else { Color::TRANSPARENT }).hover_fill(pal.hover.alpha(pal.hover.a * 0.5))
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .on_secondary_press(move |s: &mut AppState, _, tx| {
            s.db_menu = Some(super::interactions::Menu { page: owned.clone(), block: menu_block.clone() }); tx.instant();
        })
        .children(columns.iter().enumerate().map(|(index, column)| {
            let wrap = wraps[index];
            let unique_id = is_unique_id(schema.get(&column.id));
            if column.kind == ColumnKind::Title { title_cell(s, row_id, column, wrap, pal) }
            else { cell_el(s, row_id, column, unique_id, wrap, pal) }
        }))
}

/// Hover affordance of a clickable cell: the whole cell, square, on top of the row's tint.
fn cell_hover(cell: El, pal: &'static Pal) -> El {
    cell.hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
}

fn title_cell(s: &AppState, page: &str, column: &super::Column, wrap: bool, pal: &'static Pal) -> El {
    let open_page = page.to_owned();
    let title = super::cell(&s.records, page, column).sort_text();
    let snap = s.records.get("block", page).and_then(|r| r.value["format"]["page_icon"].as_str());
    // The row's hover is the title's affordance: a click anywhere on it opens the page.
    let mut cell = row()
        .key(format!("db-cell-{page}-{}", column.id))
        .w(column.width).px(CELL_PX).gap(6.0).center_y()
        .cursor(rune::Cursor::Pointer)
        .focusable(true).press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .on_press_tx(move |s: &mut AppState, tx| {
            s.open_location(Location::Page(open_page.clone()), tx.mods().cmd, tx);
        })
        .on_middle_press({
            let open_page = page.to_owned();
            move |s: &mut AppState, tx| s.open_location_background(Location::Page(open_page.clone()), tx)
        })
        .child(crate::icon_view::page(s, snap, page, pal, 15.0));
    cell = if wrap { cell.min_h(ROW_H).py(6.0) } else { cell.h_full() };
    let title = text(title).font(T::CHROME).color(pal.text);
    let title = if wrap { title.grow(1.0).min_w(0.0).wrap() } else { title.truncate() };
    cell.child(title)
}

/// One typed cell.
fn cell_el(s: &AppState, row_id: &str, column: &super::Column, unique_id: bool, wrap: bool, pal: &'static Pal) -> El {
    let value = super::cell(&s.records, row_id, column);
    let wrapped_text = |value: String, color: Color, wrap: bool| {
        let element = text(value).font(T::CHROME).color(color);
        if wrap { element.grow(1.0).min_w(0.0).wrap() } else { element.truncate() }
    };
    let body = match (&value, column.kind) {
        (Cell::Checkbox(checked), _) => widgets::checkbox(pal, *checked, 16.0),
        (Cell::Pills(pills), _) => {
            let pills_row = row().gap(4.0);
            let pills_row = if wrap { pills_row.flex_wrap() } else { pills_row };
            pills_row.children(pills.iter().map(|(label, color)| widgets::pill(pal, label, color)))
        }
        (Cell::Url(url), _) => super::chrome::url_el(url, T::CHROME, pal.text, pal.text_muted),
        (Cell::Date(date), _) => text(date.clone()).font(T::CHROME).color(pal.text_muted).truncate(),
        (Cell::Number(number), _) => {
            let color = if unique_id { pal.text_faint } else { pal.text };
            wrapped_text(number.clone(), color, wrap)
        }
        (Cell::RichText(segments), _) => {
            super::chrome::rich_text_el(segments, T::CHROME, pal, pal.text_muted, wrap)
        }
        (Cell::Files(files), _) => super::chrome::files_el(s, row_id, files, pal, wrap),
        (Cell::Persons(names), _) => {
            super::chrome::persons_el(names, T::CHROME, pal, pal.text_muted, 18.0)
        }
        (Cell::Relations(relations), _) => {
            super::chrome::relations_el(s, relations, T::CHROME, pal, pal.text_muted, wrap)
        }
        (Cell::UniqueId(id), _) => wrapped_text(id.clone(), pal.text_muted, wrap),
        (Cell::Text(text_value), ColumnKind::Title) => wrapped_text(text_value.clone(), pal.text, wrap),
        (Cell::Text(text_value), _) => {
            let color = if unique_id { pal.text_faint } else { pal.text_muted };
            wrapped_text(text_value.clone(), color, wrap)
        }
    };
    let page = row_id.to_owned();
    let column_edit = column.clone();
    let label = format!("{}: {}", column.name, value.sort_text());
    let anchor = format!("db-cell-{}-{}", row_id, column.id);
    let editable = super::edit::editable(column.kind) && !s.read_only();
    let mut cell = row()
        .key(anchor.clone())
        .label(label)
        .w(column.width)
        .px(CELL_PX)
        .center_y();
    cell = if wrap { cell.min_h(ROW_H).py(6.0) } else { cell.h_full() };
    if matches!(value, Cell::Number(_)) && !unique_id {
        cell = cell.justify_end();
    }
    let cell = cell.child(body);
    if editable {
        cell_hover(cell, pal)
            .cursor(rune::Cursor::Pointer)
            .focusable(true).press_on_return()
            .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
            .on_press_tx(move |s: &mut AppState, tx| s.open_db_value(&page, column_edit.clone(), anchor.clone(), tx))
    } else {
        cell
    }
}


fn is_unique_id(spec: Option<&Value>) -> bool {
    let Some(spec) = spec else { return false };
    let kind = spec["type"].as_str().unwrap_or_default();
    matches!(kind, "unique_id" | "uniqueid" | "uniqueId")
        || spec["number_format"]
            .as_str()
            .is_some_and(|format| matches!(format, "unique_id" | "uniqueId" | "id"))
        || spec["unique_id"].as_bool() == Some(true)
        || spec["uniqueId"].as_bool() == Some(true)
}

/// The property-type glyph shown before a table header's name.
fn property_type_icon(kind: &str, pal: &'static Pal) -> Option<El> {
    use notion_ui::property_icons as p;
    let glyph = |value: &str| {
        Some(row().w(16.0).center().child(text(value.to_owned()).font(T::CHROME_SMALL).color(pal.text_muted)))
    };
    let icon = match kind {
        "title" => return glyph("Aa"),
        "unique_id" => return glyph("№"),
        "text" | "phone_number" | "" => &p::TEXT_LINES,
        "number" => &p::HASH,
        "select" => &p::CIRCLE_DOWN,
        "multi_select" => &icons::LIST,
        "status" => &p::BURST,
        "date" => &icons::CALENDAR,
        "created_time" | "last_edited_time" => &p::CLOCK,
        "checkbox" => &icons::SQUARE_CHECK,
        "url" => &icons::LINK,
        "email" => &icons::AT_SIGN,
        "person" | "created_by" | "last_edited_by" => &icons::USERS,
        "file" => &icons::FILE,
        "relation" => &icons::ARROW_UP_RIGHT,
        "formula" | "rollup" => &p::SIGMA,
        "place" => &icons::MAP_PIN,
        _ => &p::TEXT_LINES,
    };
    Some(icons::ic(icon, 14.0, pal.text_muted))
}

fn truthy(value: &Value) -> bool {
    value.as_bool() == Some(true)
        || value.as_str().is_some_and(|flag| matches!(flag, "true" | "yes" | "1"))
}

/// Whether the view wraps long cell text (`format.table_wrap`).
pub(super) fn table_wraps(format: &Value) -> bool {
    truthy(&format["table_wrap"])
}

/// Whether one column wraps: the view-wide setting or a per-property `wrap` flag on the
/// table_properties entry or schema property.
fn property_wraps(format: &Value, schema: &serde_json::Map<String, Value>, id: &str, global: bool) -> bool {
    if global {
        return true;
    }
    let entry = format["table_properties"]
        .as_array()
        .and_then(|properties| properties.iter().find(|property| property["property"].as_str() == Some(id)));
    entry.and_then(|property| property.get("wrap")).is_some_and(truthy)
        || schema.get(id).and_then(|spec| spec.get("wrap")).is_some_and(truthy)
}

fn aggregation_from_value(value: &Value) -> Option<String> {
    match value {
        Value::String(aggregator) if !aggregator.is_empty() => Some(aggregator.clone()),
        Value::Object(map) => map
            .get("aggregator")
            .and_then(Value::as_str)
            .or_else(|| {
                map.get("aggregation")
                    .and_then(|aggregation| aggregation.get("aggregator").and_then(Value::as_str))
            })
            .or_else(|| map.get("aggregation").and_then(Value::as_str))
            .filter(|aggregator| !aggregator.is_empty())
            .map(str::to_owned),
        _ => None,
    }
}

/// The view's configured aggregations: (property id, aggregator) from `query2.aggregations`
/// and any aggregation stored on a table_properties entry. A spec without a property
/// (Notion's row count) belongs to the title column.
pub(super) fn aggregation_specs(
    s: &AppState,
    view_id: &str,
    columns: &[super::Column],
) -> Vec<(String, String)> {
    let title = columns.iter().find(|column| column.kind == ColumnKind::Title).map(|column| column.id.clone());
    let resolve = |property: Option<&str>| -> Option<String> {
        match property {
            Some(property) if columns.iter().any(|column| column.id == property) => Some(property.to_owned()),
            Some("title") => title.clone(),
            None => title.clone(),
            Some(property) if !property.is_empty() => Some(property.to_owned()),
            _ => title.clone(),
        }
    };
    let mut specs: Vec<(String, String)> = Vec::new();
    let Some(view) = s.records.get("collection_view", view_id) else { return specs };
    if let Some(aggregations) = view.value["query2"]["aggregations"].as_array() {
        for spec in aggregations {
            let Some(aggregator) = spec["aggregator"]
                .as_str()
                .filter(|aggregator| !aggregator.is_empty())
                .map(str::to_owned)
                .or_else(|| aggregation_from_value(spec))
            else {
                continue;
            };
            let property = spec["property"]
                .as_str()
                .or_else(|| spec["aggregation"]["property"].as_str());
            let Some(property) = resolve(property) else { continue };
            if !specs.iter().any(|(existing, _)| existing == &property) {
                specs.push((property, aggregator));
            }
        }
    }
    if let Some(properties) = view.value["format"]["table_properties"].as_array() {
        for property in properties {
            let Some(aggregator) = property.get("aggregation").and_then(aggregation_from_value) else { continue };
            let Some(id) = resolve(property["property"].as_str()) else { continue };
            if !specs.iter().any(|(existing, _)| existing == &id) {
                specs.push((id, aggregator));
            }
        }
    }
    specs
}

/// The footer line of a table: each column's aggregation under that column, in Notion's
/// small uppercase style ("COUNT 6", "SUM 1,299.5"). Server values are used when present
/// (grouped tables), otherwise the values are computed from the loaded rows.
pub(super) fn aggregation_footer(
    s: &AppState,
    block_id: &str,
    kp: &str,
    columns: &[super::Column],
    specs: &[(String, String)],
    rows: &[String],
    server: Option<&Value>,
    pal: &'static Pal,
) -> Option<El> {
    if specs.is_empty() || columns.is_empty() {
        return None;
    }
    let schema = super::schema(&s.records, block_id);
    let mut has_any = false;
    let cells: Vec<El> = columns
        .iter()
        .map(|column| {
            let mut cell = row()
                .key(format!("{kp}db-agg-{}", column.id))
                .w(column.width)
                .h_full()
                .px(CELL_PX)
                .center_y();
            if column.kind == ColumnKind::Number {
                cell = cell.justify_end();
            }
            if let Some((_, aggregator)) = specs.iter().find(|(property, _)| property == &column.id) {
                let number_format = schema
                    .get(&column.id)
                    .and_then(|spec| spec["number_format"].as_str())
                    .unwrap_or("number");
                let value = server
                    .and_then(|results| results.get(column.id.as_str()))
                    .and_then(|result| aggregation_result_text(result, aggregator, number_format))
                    .or_else(|| computed_aggregation(s, rows, column, aggregator, number_format));
                if let Some(value) = value {
                    has_any = true;
                    let label = format!("{} {value}", aggregator_label(aggregator));
                    cell = cell.child(
                        text(label)
                            .font(T::CHROME_SMALL)
                            .color(pal.text_muted)
                            .truncate(),
                    );
                }
            }
            cell
        })
        .collect();
    has_any.then(|| {
        row()
            .key(format!("{kp}db-aggregations"))
            .w_full()
            .h(32.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], pal.table_row_divider)
            .children(cells)
    })
}

/// "SUM 19" for one property aggregation result, using the column's number format.
#[cfg(test)]
pub(super) fn aggregation_text(aggregator: &str, column: &super::Column, result: &Value) -> Option<String> {
    let value = aggregation_result_text(result, aggregator, &column.number_format)?;
    Some(format!("{} {value}", aggregator_label(aggregator)))
}

fn aggregation_result_text(result: &Value, aggregator: &str, number_format: &str) -> Option<String> {
    let value = result
        .get("value")
        .or_else(|| result.get("aggregationResult").and_then(|inner| inner.get("value")))
        .unwrap_or(result);
    match value {
        Value::Null => None,
        Value::Number(number) => number
            .as_f64()
            .map(|number| format_aggregation_number(number, aggregator, number_format)),
        Value::String(text) => (!text.is_empty()).then(|| text.clone()),
        Value::Bool(flag) => Some(if *flag { "Yes" } else { "No" }.to_owned()),
        other if other.is_object() || other.is_array() => None,
        other => Some(other.to_string()),
    }
}

fn cell_empty(cell: &Cell) -> bool {
    match cell {
        Cell::Checkbox(_) => false,
        Cell::Pills(pills) => pills.is_empty(),
        _ => cell.sort_text().trim().is_empty(),
    }
}

fn cell_number(cell: &Cell) -> Option<f64> {
    match cell {
        // Number cells hold the formatted text ("CHF 1,000.00", "42%"), so read the digits back.
        Cell::Number(raw) => {
            let digits: String = raw.chars().filter(|c| c.is_ascii_digit() || matches!(c, '.' | '-')).collect();
            let number = digits.parse::<f64>().ok()?;
            Some(if raw.trim_end().ends_with('%') { number / 100.0 } else { number })
        }
        Cell::Text(raw) | Cell::Date(raw) | Cell::Url(raw) | Cell::UniqueId(raw) => {
            raw.trim().replace(',', "").parse::<f64>().ok()
        }
        Cell::RichText(segments) => segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect::<String>()
            .trim()
            .replace(',', "")
            .parse::<f64>()
            .ok(),
        Cell::Checkbox(checked) => Some(if *checked { 1.0 } else { 0.0 }),
        Cell::Pills(_) | Cell::Files(_) | Cell::Persons(_) | Cell::Relations(_) => None,
    }
}

fn computed_aggregation(
    s: &AppState,
    rows: &[String],
    column: &super::Column,
    aggregator: &str,
    number_format: &str,
) -> Option<String> {
    let cells: Vec<Cell> = rows.iter().map(|row| super::cell(&s.records, row, column)).collect();
    let total = rows.len();
    let filled = cells.iter().filter(|cell| !cell_empty(cell)).count();
    let percentage = |part: usize| -> String {
        if total == 0 {
            "0%".to_owned()
        } else {
            format!("{}%", trim_decimal(part as f64 * 100.0 / total as f64))
        }
    };
    let numbers: Vec<f64> = cells.iter().filter_map(cell_number).collect();
    let checked = cells
        .iter()
        .filter(|cell| matches!(cell, Cell::Checkbox(true)))
        .count();
    let numeric = |value: f64| format_number_with_format(value, number_format);
    match aggregator {
        "count" | "count_all" => Some(total.to_string()),
        "count_values" | "count_not_empty" => Some(filled.to_string()),
        "count_empty" => Some((total - filled).to_string()),
        "count_unique" => {
            let mut values: Vec<String> = cells
                .iter()
                .filter(|cell| !cell_empty(cell))
                .map(Cell::sort_text)
                .collect();
            values.sort();
            values.dedup();
            Some(values.len().to_string())
        }
        "percent_empty" => Some(percentage(total - filled)),
        "percent_not_empty" => Some(percentage(filled)),
        "checked" => Some(checked.to_string()),
        "unchecked" => Some(total.saturating_sub(checked).to_string()),
        "percent_checked" => Some(percentage(checked)),
        "percent_unchecked" => Some(percentage(total.saturating_sub(checked))),
        "sum" => Some(numeric(numbers.iter().sum())),
        "average" | "average_with_empty" => {
            let divisor = if aggregator == "average_with_empty" { total } else { numbers.len() };
            if divisor == 0 {
                None
            } else {
                Some(numeric(numbers.iter().sum::<f64>() / divisor as f64))
            }
        }
        "median" => {
            if numbers.is_empty() {
                return None;
            }
            let mut sorted = numbers.clone();
            sorted.sort_by(f64::total_cmp);
            let middle = sorted.len() / 2;
            let median = if sorted.len() % 2 == 1 {
                sorted[middle]
            } else {
                (sorted[middle - 1] + sorted[middle]) / 2.0
            };
            Some(numeric(median))
        }
        "min" => numbers.iter().copied().reduce(f64::min).map(numeric),
        "max" => numbers.iter().copied().reduce(f64::max).map(numeric),
        "range" => numbers
            .iter()
            .copied()
            .reduce(f64::min)
            .zip(numbers.iter().copied().reduce(f64::max))
            .map(|(min, max)| numeric(max - min)),
        _ => None,
    }
}

fn aggregator_label(aggregator: &str) -> String {
    match aggregator {
        "sum" => "SUM",
        "average" | "average_with_empty" => "AVERAGE",
        "median" => "MEDIAN",
        "min" => "MIN",
        "max" => "MAX",
        "range" => "RANGE",
        "count" => "COUNT",
        "count_all" => "COUNT ALL",
        "count_values" => "COUNT VALUES",
        "count_empty" => "COUNT EMPTY",
        "count_not_empty" => "COUNT NOT EMPTY",
        "count_unique" => "COUNT UNIQUE",
        "percent_empty" => "PERCENT EMPTY",
        "percent_not_empty" => "PERCENT NOT EMPTY",
        "checked" => "CHECKED",
        "unchecked" => "UNCHECKED",
        "percent_checked" => "PERCENT CHECKED",
        "percent_unchecked" => "PERCENT UNCHECKED",
        other => return other.to_ascii_uppercase(),
    }
    .to_owned()
}

fn format_aggregation_number(value: f64, aggregator: &str, number_format: &str) -> String {
    if !value.is_finite() {
        return String::new();
    }
    if aggregator.starts_with("percent_") {
        return format!("{}%", trim_decimal(value));
    }
    if matches!(
        aggregator,
        "count" | "count_all" | "count_values" | "count_empty" | "count_not_empty"
            | "count_unique" | "checked" | "unchecked"
    ) {
        if value.fract().abs() < 1e-9 {
            return format!("{value:.0}");
        }
        return trim_decimal(value);
    }
    format_number_with_format(value, number_format)
}

fn trim_decimal(value: f64) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let rounded = (value * 100.0).round() / 100.0;
    if rounded.abs() < 0.005 {
        return "0".to_owned();
    }
    let mut text = format!("{rounded:.2}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

/// Format a number the way the property's Notion number_format does, reusing the
/// shared property-value formatter.
pub(super) fn format_number_with_format(value: f64, number_format: &str) -> String {
    super::format::format_number_value(value, number_format)
}
/// Notion's "Load more" row under the loaded rows: the server has more.
pub(super) fn load_more_row(block_id: &str, kp: &str, busy: bool, pal: &'static Pal) -> El {
    let block = block_id.to_owned();
    row()
            .key(format!("{kp}db-load-more"))
            .label("Load more")
            .w_full().h(ROW_H).px(CELL_PX).gap(6.0).center_y()
            .border_sides([0.0, 0.0, 1.0, 0.0], pal.table_row_divider)
            .hover_fill(pal.hover)
            .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
            .cursor(rune::Cursor::Pointer)
            .focusable(true).press_on_return()
            .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
            .on_press_tx(move |s: &mut AppState, tx| {
                s.load_more_db_rows(&block);
                tx.instant();
            })
            .child(icons::ic(&icons::ARROW_DOWN, 15.0, pal.text_faint))
            .child(text(if busy { "Loading…" } else { "Load more" }).font(T::CHROME).color(pal.text_faint))
}

fn empty_state(pal: &'static Pal) -> El {
    col()
        .w_full()
        .py(40.0)
        .center()
        .gap(8.0)
        .child(icons::ic(&icons::DATABASE, 24.0, pal.text_faint))
        .child(text("No rows yet").font(T::CHROME_LARGE).color(pal.text_muted))
        .child(text("Use New to add the first entry").font(T::CHROME_SMALL).color(pal.text_faint))
}

#[cfg(test)]
mod tests {
    use super::*;
    use notion_model::RecordMap;

    fn table_records(wrap: bool) -> RecordMap {
        let note = if wrap {
            "This is a deliberately long note that wraps across several lines inside a narrow text cell instead of being cut off."
        } else {
            "Short note"
        };
        let response = serde_json::json!({
            "recordMap": {
                "block": {
                    "db-1": { "value": { "value": {
                        "id": "db-1", "type": "collection_view", "alive": true, "version": 3,
                        "collection_id": "col-1", "view_ids": ["view-1"],
                        "format": { "collection_pointer": { "id": "col-1", "table": "collection" } }
                    } } },
                    "row-1": { "value": { "value": {
                        "id": "row-1", "type": "page", "alive": true, "version": 2,
                        "properties": {
                            "title": [["Alpha"]],
                            "n": [["1000"]],
                            "budget": [["500099.98"]],
                            "note": [[note]],
                            "id": [["BUG-7"]]
                        }
                    } } },
                    "row-2": { "value": { "value": {
                        "id": "row-2", "type": "page", "alive": true, "version": 2,
                        "properties": {
                            "title": [["Beta"]],
                            "n": [["299.5"]],
                            "budget": [["0"]],
                            "note": [["Second note"]],
                            "id": [["BUG-8"]]
                        }
                    } } }
                },
                "collection": {
                    "col-1": { "value": { "value": {
                        "id": "col-1", "version": 1,
                        "name": [["Tasks"]],
                        "icon": "📣",
                        "schema": {
                            "title": { "name": "Name", "type": "title" },
                            "n": { "name": "Points", "type": "number", "number_format": "number_with_commas" },
                            "budget": { "name": "Budget", "type": "number", "number_format": "swiss_franc" },
                            "note": { "name": "Note", "type": "text" },
                            "id": { "name": "Bug ID", "type": "unique_id" }
                        }
                    } } }
                },
                "collection_view": {
                    "view-1": { "value": { "value": {
                        "id": "view-1", "version": 1, "type": "table", "name": "Table",
                        "query2": { "aggregations": [
                            { "property": "title", "aggregator": "count" },
                            { "property": "n", "aggregator": "sum" },
                            { "property": "budget", "aggregator": "average" }
                        ] },
                        "format": {
                            "table_wrap": wrap,
                            "table_properties": [
                                { "property": "id", "visible": true, "width": 90.0 },
                                { "property": "title", "visible": true, "width": 200.0 },
                                { "property": "n", "visible": true, "width": 160.0 },
                                { "property": "budget", "visible": true, "width": 220.0 },
                                { "property": "note", "visible": true, "width": 160.0 }
                            ]
                        }
                    } } }
                }
            }
        });
        RecordMap::from_response(response)
    }

    fn table_runtime(wrap: bool) -> rune::Runtime<AppState> {
        let mut s = AppState::default();
        s.records = table_records(wrap).into();
        s.db.insert(
            "db-1".into(),
            crate::db::DbState {
                rows: vec!["row-1".into(), "row-2".into()],
                ..Default::default()
            },
        );
        let view: fn(&AppState, &mut rune::Cx<AppState>) -> rune::El =
            |s, _| super::db_view(s, "db-1", notion_ui::Pal::new(true));
        let mut rt = rune::Runtime::new(s, view, (1200.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    #[test]
    fn header_icons_column_order_and_footer_aggregations() {
        let rt = table_runtime(false);
        let rect = |key: &str| rt.presented(key).unwrap_or_else(|| panic!("{key}")).0;
        let (id, title, n, budget, note) = (
            rect("db-col-id"),
            rect("db-col-title"),
            rect("db-col-n"),
            rect("db-col-budget"),
            rect("db-col-note"),
        );
        assert!(id[0] < title[0] && title[0] < n[0] && n[0] < budget[0] && budget[0] < note[0]);
        let texts: Vec<String> = rt.elements().into_iter().filter_map(|element| element.text).collect();
        assert!(texts.iter().any(|text| text == "Aa"), "title property icon: {texts:?}");
        assert!(texts.iter().any(|text| text == "№"), "unique id property icon: {texts:?}");
        assert!(texts.iter().any(|text| text == "COUNT 2"), "{texts:?}");
        assert!(texts.iter().any(|text| text == "SUM 1,299.5"), "{texts:?}");
        assert!(texts.iter().any(|text| text == "AVERAGE CHF 250,049.99"), "{texts:?}");
        for column in ["id", "title", "n", "budget"] {
            let header = rect(&format!("db-col-{column}"));
            let footer = rect(&format!("db-agg-{column}"));
            assert!((header[0] - footer[0]).abs() <= 2.0, "{column}: header {header:?} footer {footer:?}");
        }
    }

    #[test]
    fn number_cells_are_right_aligned() {
        let rt = table_runtime(false);
        let cell = rt.presented("db-cell-row-1-n").unwrap().0;
        let elements = rt.elements();
        let number = elements
            .iter()
            .find(|element| element.text.as_deref() == Some("1,000"))
            .expect("number cell text");
        let right = number.rect[0] + number.rect[2];
        assert!(right <= cell[0] + cell[2] - CELL_PX + 1.0, "text {number:?} cell {cell:?}");
        assert!(right >= cell[0] + cell[2] - CELL_PX - 2.0, "text {number:?} cell {cell:?}");
    }

    #[test]
    fn wrapped_cells_grow_their_row_height() {
        let unwrapped = table_runtime(false);
        let wrapped = table_runtime(true);
        let flat = unwrapped.presented("db-cell-row-1-note").unwrap().0[3];
        let tall = wrapped.presented("db-cell-row-1-note").unwrap().0[3];
        assert!((flat - ROW_H).abs() < 1.0, "default row height {flat}");
        assert!(tall > ROW_H + 8.0, "wrapped row height {tall}");
    }

    #[test]
    fn aggregation_number_formats_match_notions_formats() {
        assert_eq!(format_number_with_format(1234.5, "number"), "1234.5");
        assert_eq!(format_number_with_format(1299.5, "number_with_commas"), "1,299.5");
        assert_eq!(format_number_with_format(250049.99, "swiss_franc"), "CHF 250,049.99");
        assert_eq!(format_number_with_format(0.0, "swiss_franc"), "CHF 0.00");
        assert_eq!(format_number_with_format(0.998, "percent"), "99.8%");
        assert_eq!(format_number_with_format(1.5, "percent"), "150%");
        assert_eq!(format_number_with_format(-1234.5, "number_with_commas"), "-1,234.5");
    }

    #[test]
    fn inline_table_uses_the_full_page_width_and_scrolls_sideways() {
        let mut s = AppState::default();
        crate::db::views_scene::install(&mut s, "table", true);
        let mut rt = rune::Runtime::new(s, crate::shell::root_view, (1440.0, 900.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.1);
        let table = rt.presented("db-pt:db-table").expect("inline table scroller").0;
        let viewport = rt.state.tabs.active_tab().map_or(0.0, |tab| tab.editor.viewport_width());
        assert!(viewport > 0.0);
        let full = viewport - 2.0 * EditorMetrics::SIDE_PADDING;
        assert!(
            table[2] > EditorMetrics::CONTENT_MAX_WIDTH + 10.0,
            "inline table should extend past the text column: table {table:?} viewport {viewport}"
        );
        assert!((table[2] - full).abs() < 4.0, "table {table:?} full {full}");
        let before = rt.presented("db-pt:db-frame").expect("table frame").0;
        rt.update(|_, tx| tx.scroll_to_x("db-pt:db-table".to_owned(), 250.0));
        rt.frame(0.1);
        let after = rt.presented("db-pt:db-frame").expect("scrolled table frame").0;
        assert!(after[0] < before[0] - 100.0, "horizontal scroll moves the wide table: {before:?} -> {after:?}");
    }
}
