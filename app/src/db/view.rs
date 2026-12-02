//! Database table: view tabs, typed cells and local-first row interactions.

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
                    }
                    if let Some(state) = s.db.get_mut(&tabs_block) {
                        state.rows.clear();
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
        .hover(pal.button.mix(if pal.dark { Color::BLACK } else { Color::WHITE }, 0.08))
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
            s.add_db_page(&block_owned, &new_view_id, false, tx);
        })
        .child(icons::ic(&icons::PLUS, 14.0, pal.button_text))
        .child(text("New").font(T::CHROME_MEDIUM).color(rune::Color::WHITE));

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

    let header: Vec<El> = std::iter::once(row().w(18.0).h(30.0)).chain(columns
        .iter()
        .map(|column| {
            let label = column.name.clone();
            row()
                .key(format!("{kp}db-col-{}", column.id))
                .w(column.width)
                .h(30.0)
                .px(2.0)
                .py(1.0)
                .child(row().w_full().h_full().px(6.0).gap(4.0).center_y()
                .radius(6.0)
                .hover_fill(pal.hover)
                .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
                .child(
                    text(label)
                        .font(T::CHROME_SMALL)
                        .color(pal.text_muted)
                        .truncate(),
                ))

        }))
        .collect();

    // Columns keep their widths. Inside the sideways scroller a full-width table is at least
    // as wide as the view (max-content, min-width 100%) and scrolls when the columns need more.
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
                .gap(0.0)
                .child(
                    row()
                        .key(format!("{kp}db-header"))
                        .w_full()
                        .h(32.0)
                        .py(1.0)
                        .px(4.0)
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
                        .h(row_count as f32 * 32.0)
                        .min_h(row_count as f32 * 32.0)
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
                .child({
                    let block = block_id.to_owned(); let view = view_id.clone();
                    row().w_full().h(32.0).px(4.0).py(1.0).child(
                    row().key(format!("{kp}db-new-page")).w_full().h(30.0).px(26.0).gap(8.0).center_y().radius(6.0).hover_fill(pal.hover)
                        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
                        .on_press_tx(move |s: &mut AppState, tx| s.add_db_page(&block, &view, true, tx))
                        .child(icons::ic(&icons::PLUS, 14.0, pal.text_faint))
                        .child(text("New page").font(T::CHROME).color(pal.text_faint)))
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
    super::sorted_rows(&s.records, state, block_id, &view_id)
}

/// One table row.
fn db_row(s: &AppState, row_id: &str, block_id: &str, pal: &'static Pal) -> El {
    let views = super::view_ids(&s.records, block_id);
    let Some(state) = s.db.get(block_id) else { return row().w_full().h(32.0) };
    let view_id = views.get(state.view_index).cloned().unwrap_or_default();
    let columns = super::columns(&s.records, block_id, &view_id);
    let owned = row_id.to_owned(); let menu_block = block_id.to_owned();
    let handle_page = owned.clone(); let handle_block = menu_block.clone();
    let active = s.db_menu.as_ref().is_some_and(|m| m.page == row_id)
        || state.editing.as_deref() == Some(row_id);
    row().w_full().h(32.0).px(4.0).py(1.0).child(row()
        .key(format!("db-row-{row_id}"))
        .hover_group()
        .w_full().h(30.0).center_y().radius(6.0)
        .fill(if active { pal.hover } else { Color::TRANSPARENT }).hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .on_secondary_press(move |s: &mut AppState, _, tx| {
            s.db_menu = Some(super::interactions::Menu { page: owned.clone(), block: menu_block.clone() }); tx.instant();
        })
        .child(row().key(format!("db-handle-{row_id}")).w(18.0).h(28.0).center().group_opacity(if s.db_menu.as_ref().is_some_and(|m| m.page == row_id) { 1.0 } else { 0.0 }, 1.0)
            .label("Drag to move, click to open menu")
            .on_press_tx(move |s: &mut AppState, tx| { s.db_menu = Some(super::interactions::Menu { page: handle_page.clone(), block: handle_block.clone() }); tx.instant(); })
            .child(text("⠿").font(T::CHROME).color(pal.text_muted)))
        .children(columns.iter().map(|column| {
            if column.kind == ColumnKind::Title { title_cell(s, row_id, block_id, &view_id, column, pal) }
            else { cell_el(s, row_id, column, pal) }
        })))
}

fn title_cell(s: &AppState, page: &str, block: &str, _view: &str, column: &super::Column, pal: &'static Pal) -> El {
    let state = &s.db[block];
    let body = if state.editing.as_deref() == Some(page) {
        let edit_block = block.to_owned(); let change_block = block.to_owned(); let key_block = block.to_owned(); let blur_block = block.to_owned();
        rune::text_input(&state.title_edit, T::CHROME).key(format!("db-title-input-{page}"))
            .label("Page title").single_line().w_full().h(30.0).color(pal.text).caret(pal.caret, pal.text_selection)
            .on_edit(move |s: &mut AppState| &mut s.db.get_mut(&edit_block).unwrap().title_edit)
            .on_input_change(move |s: &mut AppState, tx| s.db_title_changed(&change_block, tx))
            .on_focus_change(move |s: &mut AppState, focused, tx| {
                if !focused { if let Some(state) = s.db.get_mut(&blur_block) { state.editing = None; } tx.instant(); }
            })
            .on_input_key(move |s: &mut AppState, key, tx| {
                if matches!(key.key, rune::Key::Enter | rune::Key::Escape) { s.db.get_mut(&key_block).unwrap().editing = None; tx.instant(); true } else { false }
            })
    } else {
        let edit_page = page.to_owned(); let edit_block = block.to_owned();
        let open_page = page.to_owned();
        row().grow(1.0).min_w(0.0).h_full().gap(6.0).center_y()
            .child(row().grow(1.0).min_w(0.0).h_full().center_y().gap(6.0)
                .on_press_tx(move |s: &mut AppState, tx| { if tx.mods().cmd { s.open_location(Location::Page(edit_page.clone()), true, tx); } else { s.edit_db_title(&edit_block, &edit_page, tx); } })
                .child(crate::icon_view::page(s, s.records.get("block", page).and_then(|r| r.value["format"]["page_icon"].as_str()), page, pal, 15.0))
                .child(text(super::cell(&s.records, page, column).sort_text()).font(T::CHROME).color(pal.text).truncate()))
            .child(row().key(format!("db-open-{page}")).h(22.0).px(4.0).radius(3.0).border(1.0,pal.border).fill(pal.bg).group_opacity(0.0,1.0).gap(3.0).center_y()
                .on_press_tx(move |s: &mut AppState, tx| s.open_location(Location::Page(open_page.clone()), tx.mods().cmd, tx))
                .child(icons::ic(&icons::ARROW_UP_RIGHT, 12.0, pal.text_muted))
                .child(text("Open").font(T::CHROME_SMALL).color(pal.text_muted)))
    };
    row().key(format!("db-cell-{page}-{}", column.id)).w(column.width).h(32.0).px(8.0).center_y().child(body)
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
    let anchor = format!("db-cell-{}-{}", row_id, column.id);
    row()
        .key(anchor.clone())
        .w(column.width)
        .h(32.0)
        .px(8.0)
        .center_y()
        .on_press_tx(move |s: &mut AppState, tx| s.open_db_value(&page, column_edit.clone(), anchor.clone(), tx))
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
