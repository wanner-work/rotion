//! List view: one line per row, title left, list_properties right.

use super::chrome::{self, CELL_PX, CARD_INSET, ROW_H, ViewCtx};
use crate::state::AppState;
use notion_ui::{TextStyles as T, icons};
use rune::{Color, El, row, text};

/// The list view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let pal = ctx.pal;
    let state = ctx.state(s).cloned().unwrap_or_default();
    let rows = ctx.rows(s);
    let properties = super::view_properties(&s.records, ctx.block_id, ctx.view_id, "list_properties");
    let loading = state.loading && rows.is_empty();

    let lines: Vec<El> = rows
        .iter()
        .map(|row_id| list_row(s, ctx, row_id, &properties))
        .collect();

    let card = chrome::card(ctx.key("list-card"), pal)
        .w_full()
        .children(lines)
        .children(state.has_more.then(|| load_more_row(ctx, state.loading_more)))
        .child(chrome::new_page_row(
            ctx.key("list-new-page"),
            ctx.block_id,
            ctx.view_id,
            pal,
        ))
        .children(loading.then(|| chrome::loading(pal)))
        .children(
            (rows.is_empty() && !loading && !state.loading).then(|| {
                chrome::note(
                    &icons::LIST,
                    "No rows yet",
                    "Use New to add the first entry",
                    pal,
                )
            }),
        );

    let frame = chrome::frame(ctx.key("list-frame"), pal)
        .padding(CARD_INSET)
        .child(card);
    chrome::body(ctx, frame, false)
}

/// One list line: page icon and title on the left, visible properties on the right.
/// The title area shrinks first so long titles truncate before the properties.
fn list_row(
    s: &AppState,
    ctx: &ViewCtx,
    row_id: &str,
    properties: &[super::Column],
) -> El {
    let pal = ctx.pal;
    let title = chrome::row_title(s, row_id);
    let active = s.db_menu.as_ref().is_some_and(|menu| menu.page == row_id);
    let has_icon = chrome::has_icon(s, row_id);
    let values: Vec<El> = properties
        .iter()
        .filter_map(|column| chrome::value_el(s, row_id, column, pal))
        .collect();

    let title_line = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .center_y()
        .children(has_icon.then(|| chrome::row_icon(s, row_id, 16.0, pal)))
        .child(
            text(title)
                .key(ctx.key(format!("list-title-{row_id}")))
                .font(T::CHROME_MEDIUM)
                .color(pal.text)
                .truncate()
                .shrink()
                .min_w(0.0),
        );

    let line = row()
        .key(ctx.key(format!("list-row-{row_id}")))
        .w_full()
        .h(ROW_H)
        .px(CELL_PX)
        .gap(12.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], pal.table_row_divider)
        .fill(if active { pal.hover } else { Color::TRANSPARENT })
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .child(title_line)
        .children((!values.is_empty()).then(|| {
            row()
                .key(ctx.key(format!("list-props-{row_id}")))
                .gap(10.0)
                .center_y()
                .children(values)
        }));

    chrome::row_menu(chrome::opens_row(line, row_id, pal), row_id, ctx.block_id)
}

/// The server has more rows than the loaded page: ask for one more page.
fn load_more_row(ctx: &ViewCtx, busy: bool) -> El {
    let pal = ctx.pal;
    let block = ctx.block_id.to_owned();
    row()
        .key(ctx.key("list-load-more"))
        .label("Load more")
        .w_full()
        .h(ROW_H)
        .px(CELL_PX)
        .gap(6.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], pal.table_row_divider)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::Location;

    fn runtime(inline: bool) -> rune::Runtime<AppState> {
        let mut s = AppState::default();
        super::super::views_scene::install(&mut s, "list", inline);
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

    #[test]
    fn rows_sit_in_frame_and_title_stops_before_properties() {
        for inline in [false, true] {
            let mut rt = runtime(inline);
            let frame = rt.presented(&key(inline, "list-frame")).expect("frame");
            let card = rt.presented(&key(inline, "list-card")).expect("card");
            assert!(frame.0[2] > 0.0 && card.0[2] > 0.0);
            let first = rt.presented(&key(inline, "list-row-pt-1")).expect("first row");
            let second = rt.presented(&key(inline, "list-row-pt-2")).expect("second row");
            assert_eq!(first.0[3], ROW_H);
            assert_eq!(second.0[3], ROW_H);
            assert!((second.0[1] - first.0[1] - ROW_H).abs() < 0.5);
            assert!(first.0[0] >= frame.0[0] && first.0[0] + first.0[2] <= frame.0[0] + frame.0[2] + 0.5);
            let rows = rt
                .elements()
                .iter()
                .filter(|e| {
                    e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with(&key(inline, "list-row-")))
                })
                .count();
            assert_eq!(rows, 10);
            assert!(rt.find(&key(inline, "list-new-page")).is_some());

            let title = rt.presented(&key(inline, "list-title-pt-1")).expect("title");
            let props = rt.presented(&key(inline, "list-props-pt-1")).expect("props");
            assert!(title.0[0] + title.0[2] <= props.0[0] + 0.5);
            assert!(props.0[0] + props.0[2] <= frame.0[0] + frame.0[2] + 0.5);

            // A long title gets truncated instead of sliding under the properties.
            let long = "A very long row title that keeps going and going across the whole list line ".repeat(6);
            rt.update(|s, _| {
                let mut props = s.records.get("block", "pt-1").unwrap().value["properties"].clone();
                props["title"] = serde_json::json!([[long.clone()]]);
                s.records
                    .apply_operations(&[notion_model::Operation::update(
                        notion_model::Pointer::new("block", "pt-1", None),
                        serde_json::json!({"properties": props}),
                    )])
                    .unwrap();
            });
            rt.frame(0.1);
            rt.frame(0.2);
            let title = rt.presented(&key(inline, "list-title-pt-1")).expect("title");
            let props = rt.presented(&key(inline, "list-props-pt-1")).expect("props");
            assert!(title.0[0] + title.0[2] <= props.0[0] + 0.5, "inline={inline} title={:?} props={:?}", title.0, props.0);
        }
    }

    #[test]
    fn row_click_opens_page_and_right_click_opens_menu() {
        let mut rt = runtime(false);
        let (x, y) = rt.find("list-row-pt-1").expect("row");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        let location = rt.state.tabs.active_tab().unwrap().current().unwrap().location.clone();
        assert_eq!(location, Location::Page("pt-1".into()));

        let mut rt = runtime(false);
        let (x, y) = rt.find("list-row-pt-2").expect("row");
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.1);
        let menu = rt.state.db_menu.as_ref().expect("row menu");
        assert_eq!(menu.page, "pt-2");
        assert_eq!(menu.block, "db-pt");
    }

    #[test]
    fn load_more_row_asks_for_next_page() {
        let mut rt = runtime(false);
        rt.update(|s, _| {
            let state = s.db.get_mut("db-pt").unwrap();
            state.has_more = true;
            state.loading_more = false;
        });
        rt.frame(0.1);
        let (x, y) = rt.find("list-load-more").expect("load more");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.2);
        let state = &rt.state.db["db-pt"];
        assert!(state.loading_more);
        assert_eq!(state.limit, 100);
    }
}
