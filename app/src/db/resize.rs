//! Live column widths stay local until the drag finishes, then sync as one edit.
use super::Column;
use crate::state::AppState;
use notion_model::actions;
use rune::{Drag, Phase, Tx};

#[derive(Clone)]
pub struct Resize {
    view: String,
    property: String,
    start_width: f32,
    width: f32,
}

pub fn columns(s: &AppState, block: &str, view: &str) -> Vec<Column> {
    let mut columns = super::columns(&s.records, block, view);
    if let Some(resize) = s.db.get(block).and_then(|state| state.resize.as_ref())
        && resize.view == view
        && let Some(column) = columns.iter_mut().find(|column| column.id == resize.property)
    {
        column.width = resize.width;
    }
    columns
}

pub fn drag(s: &mut AppState, block: &str, view: &str, property: &str, event: &Drag, tx: &mut Tx) {
    if event.cancelled() || s.read_only() {
        if let Some(state) = s.db.get_mut(block) { state.resize = None; }
        tx.instant();
        return;
    }
    if matches!(event.phase, Phase::Down) {
        if let Some(column) = super::columns(&s.records, block, view).iter().find(|c| c.id == property) {
            s.db.entry(block.to_owned()).or_default().resize = Some(Resize {
                view: view.to_owned(), property: property.to_owned(),
                start_width: column.width, width: column.width,
            });
        }
    } else if let Some(state) = s.db.get_mut(block)
        && let Some(resize) = state.resize.as_mut()
        && resize.view == view && resize.property == property
    {
        resize.width = (resize.start_width + event.dx).clamp(60.0, 2000.0);
        if matches!(event.phase, Phase::Up) {
            let resize = state.resize.take().unwrap();
            if (resize.width - resize.start_width).abs() > 0.5 {
                let ctx = s.edit_context();
                let result = actions::resize_database_column(&s.records, &ctx, view, property, resize.width)
                    .and_then(|action| { action.apply(&mut s.records)?; Ok(action) });
                match result {
                    Ok(action) => {
                        let transactions: Vec<_> = action.clone().into_transactions().collect();
                        s.commit_transactions(&transactions, false);
                        s.db_undo = Some(action.inverse);
                    }
                    Err(error) => s.error("Database", format!("Could not resize column: {error}"), tx),
                }
            }
        }
    }
    tx.instant();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use serde_json::json;

    fn runtime(inline: bool) -> Runtime<AppState> {
        let mut s = AppState::new();
        crate::scene::scenes().iter().find(|(name, _)| *name == "db").unwrap().1(&mut s);
        let view: fn(&AppState, &mut rune::Cx<AppState>) -> rune::El = if inline {
            |s, _| super::super::view::db_view_inline(s, "page-db", notion_ui::Pal::new(true))
        } else {
            |s, _| super::super::view::db_view(s, "page-db", notion_ui::Pal::new(true))
        };
        let mut rt = Runtime::new(s, view, (1000.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    #[test]
    fn resizing_previews_then_saves_one_view_and_supports_cancel() {
        for inline in [false, true] {
            let mut rt = runtime(inline);
            let prefix = if inline { "page-db:" } else { "" };
            let key = format!("{prefix}db-resize-title");
            let original = super::super::columns(&rt.state.records, "page-db", "view-1")[0].width;
            let original_view = rt.state.records.get("collection_view", "view-1").unwrap().value.clone();
            let (x, y) = rt.find(&key).expect("title resize handle");
            rt.pointer_down(x, y);
            rt.pointer_move(x + 120.0, y);
            rt.frame(0.1);
            assert_eq!(columns(&rt.state, "page-db", "view-1")[0].width, original + 120.0);
            assert_eq!(rt.state.records.get("collection_view", "view-1").unwrap().value, original_view, "no writes during drag");
            let header = rt.presented(&format!("{prefix}db-col-title")).unwrap().0;
            let cell = rt.presented("db-cell-row-1-title").unwrap().0;
            assert!((header[2] - original - 120.0).abs() < 1.0, "header {header:?}");
            assert!((cell[2] - header[2]).abs() < 1.0);
            rt.pointer_up(x + 120.0, y);
            rt.frame(0.2);
            assert!(rt.state.db["page-db"].resize.is_none());
            assert_eq!(super::super::columns(&rt.state.records, "page-db", "view-1")[0].width, original + 120.0);
            assert!(rt.state.db_undo.is_some());
            assert_ne!(super::super::columns(&rt.state.records, "page-db", "view-2")[0].width, original + 120.0);

            let (x, y) = rt.find(&key).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_move(x - 80.0, y);
            rt.frame(0.3);
            rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
            rt.frame(0.4);
            assert!(rt.state.db["page-db"].resize.is_none());
            assert_eq!(columns(&rt.state, "page-db", "view-1")[0].width, original + 120.0);
        }
    }

    #[test]
    fn table_fills_viewport_and_scrolls_for_wide_columns() {
        for inline in [false, true] {
            let mut rt = runtime(inline);
            let prefix = if inline { "page-db:" } else { "" };
            let properties: Vec<_> = super::super::columns(&rt.state.records, "page-db", "view-1").iter()
                .map(|c| json!({"property":c.id,"visible":true,"width":60})).collect();
            rt.state.records.apply_operations(&[notion_model::Operation::new(
                notion_model::Pointer::new("collection_view", "view-1", None), &["format"], "update", json!({"table_properties":properties}),
            )]).unwrap();
            rt.frame(0.1);
            let frame = rt.presented(&format!("{prefix}db-frame")).unwrap().0;
            let table = rt.presented(&format!("{prefix}db-table")).unwrap().0;
            let padding = if inline { 0.0 } else { 2.0 * notion_ui::EditorMetrics::SIDE_PADDING };
            assert!(frame[2] >= table[2] - padding - 1.0, "frame {frame:?}, table {table:?}");
            let (x, y) = rt.find(&format!("{prefix}db-resize-title")).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_move(x + 1500.0, y);
            rt.frame(0.2);
            rt.pointer_up(x + 1500.0, y);
            rt.frame(0.3);
            let frame = rt.presented(&format!("{prefix}db-frame")).unwrap().0;
            assert!(frame[2] > table[2], "wide table overflows its horizontal viewport");
            let scroll_key = format!("{prefix}db-table");
            rt.update(move |_, tx| tx.scroll_to_x(scroll_key, 300.0));
            rt.frame(0.4);
            let scrolled = rt.presented(&format!("{prefix}db-frame")).unwrap().0;
            assert!(scrolled[0] < frame[0] - 100.0, "horizontal scrolling moves overflowing columns");
        }
    }
}
