//! Database table: view tabs, typed cells and local-first row interactions.

use super::{Cell, ColumnKind};
use crate::state::AppState;
use crate::tabs::Location;
use notion_ui::{EditorMetrics, Pal, TextStyles as T, icons, widgets};
use rune::{Color, El, col, row, text};

/// Height of one table row (header, rows, "New page", "Load more").
const ROW_H: f32 = 36.0;
/// Inner horizontal padding of every cell, header cells included, so text lines up.
const CELL_PX: f32 = 12.0;
/// The body card sits this far inside the frame; the header is shifted by it too.
const CARD_INSET: f32 = 2.0;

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
    let columns = super::resize::columns(s, block_id, &view_id);
    let non_table = s
        .records
        .get("collection_view", &view_id)
        .and_then(|view| view.value["type"].as_str().map(str::to_owned))
        .is_some_and(|kind| kind != "table");

    let block_owned = block_id.to_owned();
    let mut tabs = row()
        .gap(2.0)
        .padding(2.0)
        .radius(8.0)
        .fill(pal.hover);
    for (index, view) in views.iter().enumerate() {
        let view = view.clone();
        let title = s
            .records
            .get("collection_view", &view)
            .map(|record| {
                // View names are plain strings (older records: rich-text arrays).
                let name = &record.value["name"];
                name.as_str().map(str::to_owned).unwrap_or_else(|| {
                    name.as_array()
                        .map(|segments| {
                            segments.iter().filter_map(|segment| segment[0].as_str()).collect::<String>()
                        })
                        .unwrap_or_default()
                })
            })
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "Table".to_owned());
        let active = index == state.view_index;
        let tabs_block = block_owned.clone();
        tabs = tabs.child(
            row()
                .key(format!("{kp}db-view-{index}"))
                .h(24.0)
                .px(10.0)
                .center_y()
                .radius(6.0)
                .fill(if active { pal.surface } else { Color::TRANSPARENT })
                .hover_fill(if active { pal.surface } else { pal.hover })
                .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
                .focusable(true)
                .press_on_return()
                .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
                .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
                    if let Some(state) = s.db.get_mut(&tabs_block) {
                        state.view_index = index;
                    }
                    if let Some(state) = s.db.get_mut(&tabs_block) {
                        state.rows.clear();
                        state.reset_paging();
                    }
                    s.start_db_query(&tabs_block, &view);
                    tx.instant();
                })
                .child(
                    text(title)
                        .font(T::CHROME_MEDIUM)
                        .color(if active { pal.text } else { pal.text_muted })
                        .truncate(),
                ),
        );
    }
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

    let hint = non_table.then(|| {
        row()
            .w_fit()
            .px(8.0)
            .py(4.0)
            .radius(4.0)
            .fill(pal.hover)
            .child(
                text("This view is shown as a table")
                    .font(T::CHROME_SMALL)
                    .color(pal.text_muted),
            )
    });

    let rows = super::sorted_rows(&s.records, &state, block_id, &view_id);
    let row_count = rows.len();
    let loading = state.loading && row_count == 0;
    let key_block = block_id.to_owned();
    let build_block = block_id.to_owned();

    let header: Vec<El> = columns
        .iter()
        .map(|column| {
            let label = column.name.clone();
            let mut cell = row()
                .key(format!("{kp}db-col-{}", column.id))
                .w(column.width)
                .h_full()
                .px(CELL_PX)
                .gap(4.0)
                .center_y()
                .child(
                    text(label)
                        .font(T::CHROME_SMALL)
                        .color(pal.text_muted)
                        .truncate(),
                );
            if !s.read_only() {
                let block = block_id.to_owned();
                let view = view_id.clone();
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
        .collect();

    // Columns keep their widths. Inside the sideways scroller a full-width table is at least
    // as wide as the view (max-content, min-width 100%) and scrolls when the columns need more.
    let table_width = columns.iter().map(|column| column.width).sum::<f32>() + 2.0 * CARD_INSET + 2.0;
    let table_base = col()
        .key(format!("{kp}db-table"))
        .w_full();
    // A page-sized database fills the panel; an inline one is as tall as its rows.
    let table_base = if inline { table_base } else { table_base.grow(1.0).min_h(0.0) };
    let table_base = table_base
        .child(
            col()
                .w_full()
                .px(side)
                .pb(if inline { 8.0 } else { 64.0 })
                .child(
                // Like the editor's simple table: a tinted frame holds the header, the rows
                // sit in a rounded card inside it, split by hairlines.
                col()
                .key(format!("{kp}db-frame"))
                .w_full().min_w(table_width)
                .radius(10.0)
                .border(1.0, pal.table_frame_border)
                .fill(pal.table_frame_bg)
                .child(
                    row()
                        .key(format!("{kp}db-header"))
                        .w_full()
                        .h(32.0)
                        .pl(CARD_INSET)
                        .children(header),
                )
                .child(col().w_full().px(CARD_INSET).pb(CARD_INSET).child(
                col()
                .key(format!("{kp}db-card"))
                .w_full()
                .radius(8.0)
                .border(1.0, pal.table_card_border)
                .fill(pal.table_card_bg)
                .shadow(1.0, 1.0, pal.table_card_shadow)
                .clip_rounded(8.0)
                .child(if inline {
                    // Inside a page (and its sideways scroller) the rows render directly:
                    // a windowed list needs the vertical viewport as its nearest scroller.
                    col()
                        .key(format!("{kp}db-rows"))
                        .w_full()
                        .children(sorted_rows_of(s, block_id).iter().map(|row_id| db_row(s, row_id, block_id, pal)))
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
                .children(state.has_more.then(|| load_more_row(block_id, &kp, state.loading_more, pal)))
                .child({
                    let block = block_id.to_owned(); let view = view_id.clone();
                    row().key(format!("{kp}db-new-page")).w_full().h(ROW_H).px(CELL_PX).gap(6.0).center_y()
                        .hover_fill(pal.hover)
                        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
                        .cursor(rune::Cursor::Pointer)
                        .focusable(true).press_on_return()
                        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
                        .on_press_tx(move |s: &mut AppState, tx| s.add_db_page(&block, &view, true, tx))
                        .child(icons::ic(&icons::PLUS, 15.0, pal.text_faint))
                        .child(text("New page").font(T::CHROME).color(pal.text_faint))
                })
                .children(loading.then(|| {
                    row().w_full().py(12.0).center().child(
                        text("Loading database…")
                            .font(T::CHROME)
                            .color(pal.text_faint),
                    )
                }))
                .children((row_count == 0 && !loading && !state.loading).then(|| empty_state(pal))),
                )),
            ),
        );
    let table = if inline {
        table_base.scroll_x()
    } else {
        table_base.scroll(rune::ScrollSpec { stick_bottom: false }).scroll_xy()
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
                        .children(hint)
                        .child(new_button),
                ),
        )
        .child(table)
}

fn sorted_rows_of(s: &AppState, block_id: &str) -> Vec<String> {
    let Some(state) = s.db.get(block_id) else { return Vec::new() };
    let views = super::view_ids(&s.records, block_id);
    let view_id = views.get(state.view_index).cloned().unwrap_or_default();
    super::sorted_rows(&s.records, state, block_id, &view_id)
}

/// One table row.
fn db_row(s: &AppState, row_id: &str, block_id: &str, pal: &'static Pal) -> El {
    let views = super::view_ids(&s.records, block_id);
    let Some(state) = s.db.get(block_id) else { return row().w_full().h(ROW_H) };
    let view_id = views.get(state.view_index).cloned().unwrap_or_default();
    let columns = super::resize::columns(s, block_id, &view_id);
    let owned = row_id.to_owned(); let menu_block = block_id.to_owned();
    let active = s.db_menu.as_ref().is_some_and(|m| m.page == row_id);
    // Rows split by hairlines; the whole row lights up faintly on hover, the clickable cell
    // under the pointer a bit more, edge to edge like a spreadsheet cell.
    row()
        .key(format!("db-row-{row_id}"))
        .hover_group()
        .w_full().h(ROW_H).center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], pal.table_row_divider)
        .fill(if active { pal.hover } else { Color::TRANSPARENT }).hover_fill(pal.hover.alpha(pal.hover.a * 0.5))
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .on_secondary_press(move |s: &mut AppState, _, tx| {
            s.db_menu = Some(super::interactions::Menu { page: owned.clone(), block: menu_block.clone() }); tx.instant();
        })
        .children(columns.iter().map(|column| {
            if column.kind == ColumnKind::Title { title_cell(s, row_id, column, pal) }
            else { cell_el(s, row_id, column, pal) }
        }))
}

/// Hover affordance of a clickable cell: the whole cell, square, on top of the row's tint.
fn cell_hover(cell: El, pal: &'static Pal) -> El {
    cell.hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
}

fn title_cell(s: &AppState, page: &str, column: &super::Column, pal: &'static Pal) -> El {
    let open_page = page.to_owned();
    let title = super::cell(&s.records, page, column).sort_text();
    // The row's hover is the title's affordance: a click anywhere on it opens the page.
    row()
        .key(format!("db-cell-{page}-{}", column.id))
        .w(column.width).h_full().px(CELL_PX).gap(6.0).center_y()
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
        .child(crate::icon_view::page(s, s.records.get("block", page).and_then(|r| r.value["format"]["page_icon"].as_str()), page, pal, 15.0))
        .child(text(if title.is_empty() { "New page".to_owned() } else { title }).font(T::CHROME).color(pal.text).truncate())
}

/// One typed cell.
fn cell_el(s: &AppState, row_id: &str, column: &super::Column, pal: &'static Pal) -> El {
    let value = super::cell(&s.records, row_id, column);
    let body = match (&value, column.kind) {
        (Cell::Checkbox(checked), _) => icons::ic(
            if *checked { &icons::SQUARE_CHECK } else { &icons::SQUARE },
            16.0,
            if *checked { pal.accent } else { pal.text_faint },
        ),
        (Cell::Pills(pills), _) => row().gap(4.0).children(
            pills
                .iter()
                .map(|(label, color)| widgets::pill(pal, label, color)),
        ),
        (Cell::Url(url), _) => text(url)
            .font(T::CHROME)
            .color(pal.accent)
            .truncate(),
        (Cell::Date(date), _) => text(date.clone()).font(T::CHROME).color(pal.text_muted).truncate(),
        (Cell::Number(number), _) => text(number.clone()).font(T::CHROME).color(pal.text).truncate(),
        (Cell::Text(text_value), ColumnKind::Title) => {
            let shown = text_value.clone();
            text(shown).font(T::CHROME).color(pal.text).truncate()
        }
        (Cell::Text(text_value), _) => text(text_value.clone()).font(T::CHROME).color(pal.text_muted).truncate(),
    };
    let page = row_id.to_owned();
    let column_edit = column.clone();
    let label = format!("{}: {}", column.name, value.sort_text());
    let anchor = format!("db-cell-{}-{}", row_id, column.id);
    let editable = super::edit::editable(column.kind) && !s.read_only();
    let cell = row()
        .key(anchor.clone())
        .label(label)
        .w(column.width)
        .h_full()
        .px(CELL_PX)
        .center_y()
        .child(body);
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

/// Notion's "Load more" row under the loaded rows: the server has more.
fn load_more_row(block_id: &str, kp: &str, busy: bool, pal: &'static Pal) -> El {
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
