//! The write path (spec 3.4/3.5): ops the editor (or an app action) already
//! applied locally become durable first (the store's queue, via the pump
//! thread), then batch to the server. Acks clear rows; failures resync the
//! touched records, and the machine in sync/write_queue.rs drives offline
//! retries, the kill switch and re-login.

use crate::flows::TOAST_SECS;
use crate::state::AppState;
use crate::tabs::Location;
use crate::toasts::ToastAction;
use notion_model::Transaction;
use notion_model::actions::{self, Action, PageDestination};
use rune::Tx;
use rustc_hash::FxHashSet;

impl AppState {
    /// Ops already applied locally by the editor (Commit effect) or by an
    /// app action: persist the touched records, make the transactions
    /// durable, then batch them to the server (structural: immediately).
    pub fn commit_transactions(&mut self, transactions: &[Transaction], flush_now: bool) {
        for transaction in transactions {
            let kind = |id: &str| self.records.block(id).map(|b| b.block_type().to_owned());
            crate::activity::log(crate::activity::describe(transaction, kind));
        }
        let edited: Vec<_> = transactions.iter().flat_map(|t| &t.operations).filter(|op| op.pointer.table == "block")
            .map(|op| (op.pointer.id.clone(), self.records.block(&op.pointer.id).filter(|b| b.parent_table() == Some("collection")).and_then(|b| b.parent_id()).map(str::to_owned))).collect();
        let collections: std::collections::HashMap<_,_> = self.db.keys().filter_map(|block| crate::db::collection_id(&self.records, block).map(|c| (block.clone(),c))).collect();
        for (block, state) in &mut self.db {
            if edited.iter().any(|(id, collection)| state.rows.contains(id) || collection.as_ref().is_some_and(|c| collections.get(block) == Some(c))) { state.optimistic = true; }
        }
        if self.sync.pump().is_none() { return; }
        let mut touched = FxHashSet::default();
        for transaction in transactions {
            for op in &transaction.operations {
                if op.pointer.table == "block" {
                    touched.insert(op.pointer.id.clone());
                }
            }
            let Ok(value) = serde_json::to_value(transaction) else {
                continue;
            };
            self.track_pending(&value);
            self.wq.step(crate::sync::WqEvent::Queued);
            if let Some(pump) = self.sync.pump() { pump.queue(value, flush_now); }
        }
        self.persist_blocks(&touched);
    }

    /// Applies an app-owned action locally, persists, and queues it.
    pub(crate) fn apply_action(
        &mut self,
        action: &Action,
        tx: &mut Tx,
    ) -> Result<(), notion_model::ModelError> {
        action.apply(&mut self.records)?;
        let transactions: Vec<Transaction> = action.clone().into_transactions().collect();
        self.commit_transactions(&transactions, true);
        let touched: FxHashSet<String> = transactions
            .iter()
            .flat_map(|t| t.operations.iter().filter(|op| op.pointer.table == "block"))
            .map(|op| op.pointer.id.clone())
            .collect();
        self.persist_blocks(&touched);
        let _ = tx;
        Ok(())
    }

    /// Writes the current state of the given blocks to the store
    /// (fire-and-forget; version-guarded upsert).
    fn persist_blocks(&mut self, ids: &FxHashSet<String>) {
        let Some(store) = self.store.as_ref().map(|store| store.handle().clone()) else {
            return;
        };
        let mut inputs = Vec::with_capacity(ids.len());
        for id in ids {
            let Some(record) = self.records.get("block", id) else {
                continue;
            };
            let Ok(json) = serde_json::to_string(&record.value) else {
                continue;
            };
            inputs.push(notion_store::RecordInput::new(
                "block",
                id,
                record.version as i64,
                json,
            ));
        }
        store.put_records(inputs);
    }

    /// Cmd-N / hover plus: a subpage of the parent. Returns the new page id.
    pub fn create_subpage(&mut self, parent_id: &str, tx: &mut Tx) -> Option<String> {
        let ctx = self.edit_context();
        let action = match actions::create_page(
            &self.records,
            &ctx,
            PageDestination::Child { parent_id },
            "",
        ) {
            Ok(action) => action,
            Err(err) => {
                self.error("Pages", format!("Could not create page: {err}"), tx);
                return None;
            }
        };
        if let Err(err) = self.apply_action(&action, tx) {
            self.error("Pages", format!("Could not create page: {err}"), tx);
            return None;
        }
        Some(new_page_id(&action))
    }

    /// Plus on the Private section: a top-level private page.
    pub fn create_private_page(&mut self, tx: &mut Tx) -> Option<String> {
        let view_id = self.active_space_view_id()?.to_owned();
        let ctx = self.edit_context();
        let action = match actions::create_page(
            &self.records,
            &ctx,
            PageDestination::Private {
                space_view_id: &view_id,
            },
            "",
        ) {
            Ok(action) => action,
            Err(err) => {
                self.error("Pages", format!("Could not create page: {err}"), tx);
                return None;
            }
        };
        if let Err(err) = self.apply_action(&action, tx) {
            self.error("Pages", format!("Could not create page: {err}"), tx);
            return None;
        }
        Some(new_page_id(&action))
    }

    /// Database page creation follows the distinct L1/L2 action and position shapes.
    pub fn create_db_row(&mut self, block_id: &str, view_id: &str, at_end: bool, tx: &mut Tx) -> Option<String> {
        if self.read_only() { return None; }
        let collection = crate::db::collection_id(&self.records, block_id)?;
        let order = self.db.get(block_id).map(|s| crate::db::sorted_rows(&self.records, s, block_id, view_id)).unwrap_or_default();
        let ctx = self.edit_context();
        let action = match actions::create_database_page(&self.records, &ctx, &collection, view_id, block_id, at_end, &order) {
            Ok(action) => action,
            Err(err) => { self.error("Database", format!("Could not add row: {err}"), tx); return None; }
        };
        if let Err(err) = self.apply_action(&action, tx) {
            self.error("Database", format!("Could not add row: {err}"), tx);
            return None;
        }
        Some(new_page_id(&action))
    }

    /// Sidebar context menu: archive with an undo toast.
    pub fn archive_page(&mut self, page_id: &str, tx: &mut Tx) {
        if self.read_only() { return; }
        let ctx = self.edit_context();
        let Ok(action) = actions::delete_blocks(&self.records, &ctx, &[page_id]) else {
            self.error("Pages", "Could not archive page", tx);
            return;
        };
        if let Err(err) = self.apply_action(&action, tx) {
            self.error("Pages", format!("Could not archive: {err}"), tx);
            return;
        }
        let inverse = action.inverse.clone();
        let database_page = self.records.block(page_id).is_some_and(|b| b.parent_table() == Some("collection"));
        if database_page { self.db_undo = Some(inverse.clone()); }
        self.toasts.show(
            if database_page { "Moved to Trash" } else { "Page archived" },
            Some(("Undo".to_owned(), ToastAction::UndoArchive { ops: inverse })),
            tx.clock(),
            TOAST_SECS,
        );
        tx.instant();
    }

    /// The undo toast's action: restore locally and send one undo txn.
    pub fn undo_archive(&mut self, ops: Vec<notion_model::Operation>, tx: &mut Tx) {
        if self.read_only() { return; }
        self.sidebar.dnd.undo = None;
        self.db_undo = None;
        // A settled filtered query may already have dropped a trashed row.
        // Restore its optimistic membership immediately; page_sort places the same id back.
        let restored: Vec<_> = ops.iter().filter(|op| op.pointer.table == "block" && op.args["alive"] == true)
            .filter_map(|op| self.records.block(&op.pointer.id).filter(|b| b.parent_table() == Some("collection"))
                .and_then(|b| b.parent_id()).map(|c| (op.pointer.id.clone(), c.to_owned()))).collect();
        for (page, collection) in restored {
            let blocks: Vec<_> = self.db.keys().filter(|block| crate::db::collection_id(&self.records, block).as_deref() == Some(&collection)).cloned().collect();
            for block in blocks {
                let state = self.db.get_mut(&block).unwrap();
                if !state.rows.contains(&page) { state.rows.push(page.clone()); }
                state.optimistic = true;
            }
        }

        if let Err(err) = self.records.apply_operations(&ops) {
            self.error("Pages", format!("Could not restore: {err}"), tx);
            return;
        }
        let touched: FxHashSet<String> = ops
            .iter()
            .filter(|op| op.pointer.table == "block")
            .map(|op| op.pointer.id.clone())
            .collect();
        self.persist_blocks(&touched);
        let ctx = self.edit_context();
        let transaction = Transaction::undo(&ctx.space_id, &ctx.user_id, ctx.time_ms, ops);
        self.commit_transactions(std::slice::from_ref(&transaction), true);
        for op in &transaction.operations { self.persist_record(&op.pointer.table, &op.pointer.id); }
        tx.instant();
    }

    /// Cmd-N: a subpage of the open page (or nothing on databases).
    pub fn new_subpage(&mut self, tx: &mut Tx) {
        let Some(page_id) = self.current_page().map(str::to_owned) else {
            self.toast("Open a page first", tx);
            return;
        };
        if let Some(new_id) = self.create_subpage(&page_id, tx) {
            self.open_location(Location::Page(new_id), false, tx);
            if let Some(tab) = self.tabs.active_tab_mut() {
                tab.editor.focus_title();
            }
        }
    }

    /// Whether the page is in the active workspace's Favorites.
    pub fn is_favorite(&self, page_id: &str) -> bool {
        self.active_space_view_id().is_some_and(|view| actions::is_favorite(&self.records, view, page_id))
    }

    /// Star / "Add to Favorites": one `bookmarked_pages` op on the space view, applied
    /// locally first (the sidebar section follows at once), then queued like any write.
    pub fn toggle_favorite(&mut self, page_id: &str, tx: &mut Tx) {
        if self.read_only() { return; }
        let Some(view_id) = self.active_space_view_id().map(str::to_owned) else {
            self.toast("Favorites are not loaded yet", tx);
            return;
        };
        let favorite = !actions::is_favorite(&self.records, &view_id, page_id);
        let ctx = self.edit_context();
        let result = actions::set_favorite(&self.records, &ctx, &view_id, page_id, favorite)
            .and_then(|action| self.apply_action(&action, tx));
        if let Err(err) = result {
            self.error("Favorites", format!("Could not update Favorites: {err}"), tx);
            return;
        }
        self.persist_record("space_view", &view_id);
        // A pending favorite-reorder undo writes the whole list back; after a toggle
        // it would drop or resurrect this page, so retire it.
        let whole_list = |ops: &[notion_model::Operation]| {
            ops.iter().any(|op| op.pointer.table == "space_view" && op.args.get("bookmarked_pages").is_some())
        };
        if self.sidebar.dnd.undo.as_deref().is_some_and(whole_list) {
            self.sidebar.dnd.undo = None;
        }
        self.toasts.retain_actions(|action| !matches!(action, ToastAction::UndoArchive { ops } if whole_list(ops)));
        tx.instant();
    }

    /// Opens the page on app.notion.com (the Notion app takes the link when installed).
    pub fn open_in_notion(&mut self, page_id: &str, tx: &mut Tx) {
        crate::activity::log("Opened page in Notion");
        let _ = tx.open_url(&notion_url(page_id));
    }

    /// Writes one non-block record (e.g. the space view) to the store.
    pub(crate) fn persist_record(&mut self, table: &str, id: &str) {
        let Some(store) = self.store.as_ref().map(|store| store.handle().clone()) else { return };
        let Some(record) = self.records.get(table, id) else { return };
        let Ok(json) = serde_json::to_string(&record.value) else { return };
        store.put_records(vec![notion_store::RecordInput::new(table, id, record.version as i64, json)]);
    }

    pub fn toast(&mut self, message: impl Into<String>, tx: &mut Tx) {
        self.toasts.show(message, None, tx.clock(), TOAST_SECS);
        tx.instant();
    }

    /// An error toast with a "Report" button: the report keeps the error and the steps before
    /// it (`area` starts the issue title: "Editor", "Sync", "Database", …).
    pub fn error(&mut self, area: &str, message: impl Into<String>, tx: &mut Tx) {
        self.error_at(area, message, tx.clock());
        tx.instant();
    }

    /// [`Self::error`] where only the clock is at hand.
    pub fn error_at(&mut self, area: &str, message: impl Into<String>, now: f64) {
        let message = message.into();
        let report = crate::report::Report::capture(area, &message);
        self.toasts.report(message, report, now);
    }
}

/// The page's Notion link: `https://app.notion.com/p/<id without dashes>`.
pub fn notion_url(page_id: &str) -> String {
    format!("https://app.notion.com/p/{}", page_id.replace('-', ""))
}

/// The new page id an action's caret hint carries.
fn new_page_id(action: &Action) -> String {
    match &action.caret {
        notion_model::CaretHint::Page(id) => id.clone(),
        _ => String::new(),
    }
}
