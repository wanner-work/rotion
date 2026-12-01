//! The database table view: view tabs, header sort, typed cells, rows via
//! virtual_rows. Read-only except New entry (spec 8).

use super::{Cell, ColumnKind};
use crate::state::AppState;
use crate::tabs::Location;
use notion_ui::{EditorMetrics, Pal, TextStyles as T, icons, widgets};
use rune::{Color, El, col, row, text};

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
    let columns = super::columns(&s.records, block_id, &view_id);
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
                        state.sort = None;
                    }
                    s.sync.submit_query_db(&tabs_block, &view);
                    if let Some(state) = s.db.get_mut(&tabs_block) {
                        state.loading = true;
                    }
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
    let collection = super::collection_id(&s.records, block_id).unwrap_or_default();
    let new_button = row()
        .key(format!("{kp}db-new"))
        .h(28.0)
        .px(10.0)
        .center_y()
        .gap(6.0)
        .radius(6.0)
        .fill(pal.button)
        .hover(pal.button.mix(if pal.dark { Color::BLACK } else { Color::WHITE }, 0.08))
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
            let collection = collection.clone();
            let view_id = new_view_id.clone();
            if let Some(new_id) = s.create_db_row(&collection, &view_id, tx) {
                if let Some(state) = s.db.get_mut(&block_owned) {
                    state.rows.push(new_id);
                }
            }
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

    let rows = super::sorted_rows(&s.records, &state, &columns);
    let row_count = rows.len();
    let loading = state.loading && row_count == 0;
    let key_block = block_id.to_owned();
    let build_block = block_id.to_owned();

    let header: Vec<El> = columns
        .iter()
        .map(|column| {
            let sort_block = block_id.to_owned();
            let property = column.id.clone();
            let sort = state.sort.clone().filter(|sort| sort.property == column.id);
            let label = column.name.clone();
            let direction = sort.as_ref().map(|sort| {
                if sort.descending { &icons::ARROW_DOWN } else { &icons::ARROW_UP }
            });
            row()
                .key(format!("{kp}db-col-{}", column.id))
                .w(column.width)
                .h(30.0)
                .px(8.0)
                .gap(4.0)
                .center_y()
                .radius(4.0)
                .hover_fill(pal.hover)
                .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
                .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
                    let Some(state) = s.db.get_mut(&sort_block) else { return };
                    state.sort = match &state.sort {
                        Some(sort) if sort.property == property && !sort.descending => {
                            Some(super::Sort { property: property.clone(), descending: true })
                        }
                        Some(sort) if sort.property == property => None,
                        _ => Some(super::Sort { property: property.clone(), descending: false }),
                    };
                    tx.instant();
                })
                .child(
                    text(label)
                        .font(T::CHROME_SMALL)
                        .color(if sort.is_some() { pal.text } else { pal.text_muted })
                        .truncate(),
                )
                .children(direction.map(|icon| icons::ic(icon, 12.0, pal.text_muted)))
        })
        .collect();

    // Columns keep their widths; a narrower window scrolls the table sideways.
    let columns_width: f32 = columns.iter().map(|column| column.width).sum();
    let table_base = col()
        .key(format!("{kp}db-table"))
        .w_full();
    // A page-sized database fills the panel; an inline one is as tall as its rows.
    let table_base = if inline { table_base } else { table_base.grow(1.0).min_h(0.0) };
    let table_base = table_base
        .child(
            col()
                .w_full()
                .min_w(columns_width + 2.0 * side)
                .px(side)
                .pb(if inline { 8.0 } else { 64.0 })
                .gap(0.0)
                .child(
                    row()
                        .key(format!("{kp}db-header"))
                        .w_full()
                        .h(32.0)
                        .py(1.0)
                        .border_sides([0.0, 0.0, 1.0, 0.0], pal.border)
                        .children(header),
                )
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
                        .grow(1.0)
                        .min_h(0.0)
                        .growth(rune::GrowthSpec::default())
                        .virtual_rows(
                            row_count,
                            32.0,
                            move |s: &AppState, index| {
                                let rows = sorted_rows_of(s, &key_block);
                                rows.get(index).cloned().unwrap_or_default().into()
                            },
                            move |s: &AppState, index| {
                                let rows = sorted_rows_of(s, &build_block);
                                let Some(row_id) = rows.get(index).cloned() else {
                                    return row().w_full().h(32.0);
                                };
                                db_row(s, &row_id, &build_block, pal)
                            },
                        )
                })
                .children(loading.then(|| {
                    row().w_full().py(12.0).center().child(
                        text("Loading database…")
                            .font(T::CHROME)
                            .color(pal.text_faint),
                    )
                }))
                .children((row_count == 0 && !loading && !state.loading).then(|| empty_state(pal))),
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
    let columns = super::columns(&s.records, block_id, &view_id);
    super::sorted_rows(&s.records, state, &columns)
}

/// One table row.
fn db_row(s: &AppState, row_id: &str, block_id: &str, pal: &'static Pal) -> El {
    let views = super::view_ids(&s.records, block_id);
    let Some(state) = s.db.get(block_id) else { return row().w_full().h(32.0) };
    let view_id = views.get(state.view_index).cloned().unwrap_or_default();
    let columns = super::columns(&s.records, block_id, &view_id);
    let owned = row_id.to_owned();
    row()
        .key(format!("db-row-{row_id}"))
        .w_full()
        .h(32.0)
        .center_y()
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
            s.open_location(Location::Page(owned.clone()), tx.mods().cmd, tx);
        })
        .children(columns.iter().map(|column| {
            cell_el(s, row_id, column, pal)
        }))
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
            let shown = if text_value.is_empty() { "Untitled".to_owned() } else { text_value.clone() };
            text(shown).font(T::CHROME).color(pal.text).truncate()
        }
        (Cell::Text(text_value), _) => text(text_value.clone()).font(T::CHROME).color(pal.text_muted).truncate(),
    };
    row()
        .key(format!("db-cell-{}-{}", row_id, column.id))
        .w(column.width)
        .h(32.0)
        .px(8.0)
        .center_y()
        .child(body)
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
