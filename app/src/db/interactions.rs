use crate::state::AppState;
use crate::tabs::Location;
use notion_model::actions;
use rune::Tx;

#[derive(Clone)]
pub struct Menu {
    pub page: String,
    pub block: String,
}

impl AppState {
    /// New (top) and the "New page" row (bottom): create the row, open it in a new
    /// tab and focus its title.
    pub fn add_db_page(&mut self, block: &str, view: &str, at_end: bool, tx: &mut Tx) {
        if let Some(page) = self.create_db_row(block, view, at_end, tx) {
            let state = self.db.entry(block.to_owned()).or_default();
            if at_end {
                state.rows.push(page.clone());
            } else {
                state.rows.insert(0, page.clone());
            }
            state.optimistic = true;
            self.open_location(Location::Page(page), true, tx);
            if let Some(tab) = self.tabs.active_tab_mut() {
                tab.editor.focus_title();
            }
        }
        tx.instant();
    }
}

impl AppState {
    pub fn duplicate_db_page(&mut self, block: &str, view: &str, source: &str, tx: &mut Tx) {
        if self.read_only() {
            return;
        }
        let Some(collection) = super::collection_id(&self.records, block) else {
            return;
        };
        let ctx = self.edit_context();
        let Some(source_record) = self.records.get("block", source) else {
            return;
        };
        let mut properties = source_record.value["properties"].clone();
        if let Some(props) = properties.as_object_mut() {
            props.remove("title");
        }
        let title = format!(
            "{} (1)",
            self.records
                .block(source)
                .map(|b| b.title())
                .unwrap_or_default()
        );
        let order = self
            .db
            .get(block)
            .map(|s| super::sorted_rows(&self.records, s, block, view))
            .unwrap_or_default();
        let Ok(mut action) = actions::create_database_page(
            &self.records,
            &ctx,
            &collection,
            view,
            block,
            true,
            &order,
        ) else {
            return;
        };
        // Duplication copies source values, never creation defaults from a view filter.
        action.follow_up.clear();
        action.transaction.debug.user_action =
            "selectableBlockActions.duplicateBlocksSynchronous".into();
        let page = action.transaction.operations[0].pointer.id.clone();
        if let Some(op) = action
            .transaction
            .operations
            .iter_mut()
            .rev()
            .find(|op| op.path == ["page_sort"])
        {
            op.args["after"] = serde_json::json!(source);
        }
        action
            .transaction
            .operations
            .push(notion_model::Operation::update(
                notion_model::Pointer::block(&page, &ctx.space_id),
                serde_json::json!({"properties": properties, "copied_from": source}),
            ));
        if self.apply_action(&action, tx).is_err() {
            return;
        }
        if let Ok(title) = actions::type_text(&self.records, &ctx, &page, 0, &title) {
            let _ = self.apply_action(&title, tx);
        }
        let state = self.db.entry(block.to_owned()).or_default();
        let position = state
            .rows
            .iter()
            .position(|id| id == source)
            .map(|i| i + 1)
            .unwrap_or(state.rows.len());
        state.rows.insert(position, page);
        state.optimistic = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    fn runtime() -> Runtime<AppState> {
        let mut state = AppState::new();
        crate::scene::scenes()
            .iter()
            .find(|(name, _)| *name == "db")
            .unwrap()
            .1(&mut state);
        let mut rt = Runtime::new(
            state,
            crate::shell::root_view,
            (1280.0, 800.0),
            Env::new(false, 1.0),
        );
        rt.frame(0.0);
        rt
    }
    fn tap(rt: &mut Runtime<AppState>, key: &str) {
        let (x, y) = rt.find(key).expect("visible control");
        rt.pointer_move(x, y);
        rt.frame(0.1);
        assert_eq!(rt.cursor(), rune::Cursor::Pointer, "{key}");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
    }

    #[test]
    fn title_cell_opens_page_without_inline_editing_or_separate_open_button() {
        for offset in [18.0, 110.0, 265.0] {
            let mut rt = runtime();
            assert!(rt.find("db-open-row-1").is_none());
            let tabs = rt.state.tabs.tabs.len();
            let (rect, _) = rt.presented("db-cell-row-1-title").unwrap();
            let (x, y) = (rect[0] + offset, rect[1] + rect[3] / 2.0);
            rt.pointer_move(x, y);
            rt.frame(0.1);
            assert_eq!(rt.cursor(), rune::Cursor::Pointer);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.1);
            assert_eq!(rt.state.current_page(), Some("row-1"));
            assert_eq!(rt.state.tabs.tabs.len(), tabs);
            assert!(rt.find("db-title-input-row-1").is_none());
        }
    }

    #[test]
    fn both_new_controls_open_a_new_tab_with_focused_title() {
        let mut rt = runtime();
        let tabs = rt.state.tabs.tabs.len();
        tap(&mut rt, "db-new");
        rt.frame(0.1);
        rt.frame(0.1);
        assert_eq!(rt.state.tabs.tabs.len(), tabs + 1);
        let page = rt.state.current_page().unwrap().to_owned();
        assert_eq!(rt.state.records.block(&page).unwrap().title(), "");
        assert_eq!(crate::titlebar::tab_title(&rt.state, rt.state.tabs.active), "New page");
        assert_eq!(crate::shell::breadcrumb_chain(&rt.state, &page).iter().map(|(_, title)| title.as_str()).collect::<Vec<_>>(), ["Tasks", "New page"]);
        assert_eq!(rt.presented_focus_key(), Some(format!("editor-scroll-{page}").as_str()));
        let (caret, opacity) = rt.presented(&format!("caret-blink-{page}-1")).expect("visible title caret");
        assert!(opacity > 0.0 && caret[3] > 20.0 && caret[3] < 60.0);

        rt.key(KeyEvent {
            key: Key::Text("Focused title".into()),
            mods: Mods::default(),
        });
        rt.frame(0.1);
        assert_eq!(
            rt.state
                .records
                .block(&page)
                .unwrap()
                .crdt()
                .unwrap()
                .visible_text(),
            "Focused title"
        );
        assert_eq!(crate::titlebar::tab_title(&rt.state, rt.state.tabs.active), "Focused title");
        assert_eq!(crate::shell::breadcrumb_chain(&rt.state, &page).last().unwrap().1, "Focused title");
        let mut rt = runtime();
        tap(&mut rt, "db-new-page");
        rt.frame(0.1);
        rt.frame(0.1);
        assert_eq!(rt.state.tabs.tabs.len(), tabs + 1);
        let page = rt.state.current_page().unwrap().to_owned();
        assert_eq!(rt.presented_focus_key(), Some(format!("editor-scroll-{page}").as_str()));
        rt.key(KeyEvent {
            key: Key::Text("Inline title".into()),
            mods: Mods::default(),
        });
        rt.frame(0.1);
        assert_eq!(
            rt.state.records.block(&page).unwrap().title(),
            "Inline title"
        );
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(0.1);
        assert_eq!(
            super::super::sorted_rows(
                &rt.state.records,
                &rt.state.db["page-db"],
                "page-db",
                "view-1"
            )
            .last(),
            Some(&page)
        );
    }
    #[test]
    fn undo_restores_same_row_even_after_server_query_removed_it() {
        let mut rt = runtime();
        rt.update(|s, tx| s.archive_page("row-1", tx));
        assert_eq!(
            rt.state.records.get("block", "row-1").unwrap().value["alive"],
            false
        );
        rt.state
            .db
            .get_mut("page-db")
            .unwrap()
            .rows
            .retain(|id| id != "row-1");
        rt.update(|s, tx| {
            let inverse = s.db_undo.take().unwrap();
            s.undo_archive(inverse, tx);
        });
        assert_eq!(
            rt.state.records.get("block", "row-1").unwrap().value["alive"],
            true
        );
        assert!(rt.state.db["page-db"].rows.iter().any(|id| id == "row-1"));
    }
}
