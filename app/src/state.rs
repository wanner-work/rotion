//! App state: one struct the whole view reads, with the record map behind
//! `Tracked` so regions/memos can subscribe to record changes.

use crossbeam_channel::{Receiver, Sender};
use notion_api::Session;
use notion_editor::{EditorEnvOwned, EditorMut};
use notion_model::{ClientId, EditContext, RecordMap};
use notion_store::Store;
use rune::Tracked;
use rustc_hash::{FxHashMap, FxHashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::db::DbState;
use crate::quick_find::QuickFind;
use crate::session::OnboardingState;
use crate::sidebar_tree::Sidebar;
use crate::tabs::Tabs;
use crate::toasts::Toasts;

/// Messages workers send back to the UI thread (drained in `poll`).
pub enum AppEvent {
    UploadDone {
        client: std::sync::Arc<notion_api::Client>,
        space: String,
        block: String,
        result: Result<(String, String, u64), String>,
    },
    /// The login window completed (or was canceled).
    LoginDone(Result<Session, notion_api::LoginError>),
    /// Launch found a session in the keychain; the same worker goes on loading the store.
    SessionRestored(Session),
    /// The startup worker finished loading the cached world.
    StartupLoaded(Box<StartupData>),
    /// The startup worker failed before the store was open.
    StartupFailed(String),
    /// The keychain holds no session: show onboarding.
    NoSession,
}

/// Everything the startup worker loads, in one message.
pub struct StartupData {
    pub session: Session,
    pub version: String,
    pub store: Store,
    /// The cached records, parsed on the worker.
    pub records: RecordMap,
    /// The legacy strip not tied to a workspace ("tabs").
    pub tabs_json: Option<String>,
    /// Every workspace's strip (`TABS_BY_SPACE`).
    pub tabs_by_space_json: Option<String>,
    /// The workspace selected last time.
    pub active_space: Option<String>,
    /// Cached database query results (row ids per view), see `db_rows_cache`.
    pub db_rows_json: Option<String>,
    /// Last selected database view per block, see `db_views`.
    pub db_views_json: Option<String>,
    pub toggles: Vec<notion_store::ToggleEntry>,
    pub pending: Vec<serde_json::Value>,
}

/// A workspace in the switcher.
#[derive(Clone, Debug, PartialEq)]
pub struct SpaceInfo {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    /// The user's space_view id for this workspace.
    pub space_view_id: Option<String>,
}

/// Where in the lifecycle the app is: onboarding until a session lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Splash while the keychain/store startup worker runs.
    Launching,
    /// No session: log in with Notion or paste a token.
    Onboarding,
    /// Signed in (or faked in by a scene).
    Ready,
}

impl Default for Phase {
    fn default() -> Self {
        Phase::Launching
    }
}

/// A pending sidebar context menu, anchored at the row's element key.
#[derive(Clone, Debug)]
pub struct RowMenu {
    pub page_id: String,
    pub row_key: String,
}

/// Progress of a cache rebuild (page + subpages, reloaded from Notion).
#[derive(Clone, Debug, Default)]
pub struct Rebuild {
    pub root: String,
    /// Pages already queued (never twice).
    pub seen: FxHashSet<String>,
    pub pending: usize,
    pub done: usize,
    pub failed: usize,
}

#[derive(Default)]
pub struct AppState {
    pub phase: Phase,
    pub session: Option<Session>,
    pub store: Option<Store>,
    /// The logout worker (store wipe, keychain delete); the next startup waits for it, so a
    /// quick re-login never has its fresh cache or session wiped.
    pub logout_job: Option<std::thread::JoinHandle<()>>,
    /// One record map for the signed-in user, all workspaces.
    pub records: Tracked<RecordMap>,
    pub client_id: Option<ClientId>,
    /// Locally stored open toggles (persisted per user).
    pub toggles_open: FxHashSet<String>,
    /// Local-only expansion of hidden database page properties.
    pub expanded_page_properties: FxHashSet<String>,
    pub spaces: Vec<SpaceInfo>,
    pub active_space: Option<String>,
    pub sidebar: Sidebar,
    /// Hide the sidebar while keeping the current page and tab state intact.
    pub sidebar_hidden: bool,
    pub tabs: Tabs,
    /// The workspace `tabs` belong to. Each workspace keeps its own tab strip; switching
    /// stores this one and brings back the other's (see `adopt_space_tabs`).
    pub tabs_space: Option<String>,
    /// The other workspaces' strips, loaded at startup and kept in memory.
    pub parked_tabs: FxHashMap<String, crate::tabs::TabsSnapshot>,
    /// The workspace switcher's popover.
    pub workspace_menu: bool,
    /// A sidebar row's context menu.
    pub row_menu: Option<RowMenu>,
    /// A tab's context menu (the tab's index).
    pub tab_menu: Option<usize>,
    /// A tab being dragged to a new position in the strip.
    pub tab_drag: Option<crate::titlebar::TabDrag>,
    /// The sync indicator's details popover.
    pub sync_info: bool,
    /// Window-local, delayed server refresh animation.
    pub sync_progress: crate::sync_progress::SyncProgress,
    /// A running cache rebuild of a page and its subpages.
    pub rebuild: Option<Rebuild>,
    /// When the last write was acknowledged or the last poll landed.
    pub last_synced_at: Option<std::time::SystemTime>,
    /// Counts changes from Notion merged into the open page; each one replays the sync
    /// icon's short "updated" pulse (window-local).
    pub remote_updates: u32,
    pub quick_find: QuickFind,
    /// Find on page (⌘F).
    pub page_find: crate::page_find::PageFind,
    pub icons: crate::icon_view::IconCache,
    /// Image blocks' pictures (download, disk cache, decode).
    pub images: crate::image_blocks::ImageBlocks,
    /// The image block shown large over the window.
    pub image_viewer: Option<String>,
    /// PDF and file blocks' downloads for Quick Look.
    pub files: crate::file_blocks::FileBlocks,
    pub toasts: Toasts,
    /// Over-the-air updates (check, staged release, titlebar button).
    pub updater: crate::updater::Updater,
    /// The write path's mode machine + pending count.
    pub wq: crate::sync::Wq,
    /// Records protected from stale responses until their local writes settle.
    pub pending_writes: FxHashMap<String, FxHashSet<(String, String)>>,
    /// Acknowledged records remain protected until a matching server snapshot arrives
    /// (or `AWAITING_REFRESH_LIMIT` passed since the acknowledgement).
    pub awaiting_refresh: FxHashMap<(String, String), std::time::Instant>,
    /// Records whose local copy kept a change Notion rejected: the next server copy
    /// replaces them whatever its version (an optimistic edit does not raise the local
    /// version, so a plain merge would keep the rejected change and every later edit
    /// building on it would fail too).
    pub force_refresh: FxHashSet<(String, String)>,
    /// File uploads waiting until Notion saved the creation of their block.
    pub waiting_uploads: Vec<(String, std::path::PathBuf)>,
    pub sync: crate::sync::SyncEngine,
    /// Database view state per collection_view block id.
    pub db: FxHashMap<String, DbState>,
    pub db_menu: Option<crate::db::interactions::Menu>,
    pub db_value_edit: Option<crate::db::edit::ValueEditor>,
    pub db_undo: Option<Vec<notion_model::Operation>>,
    /// Last known rows per database view ("block:view"), persisted, so a database shows its
    /// rows at once after a restart while the query refreshes them.
    pub db_rows_cache: FxHashMap<String, Vec<String>>,
    /// Last selected view per database block (block id -> view id), persisted locally so
    /// inline databases reopen on the view the user left them on.
    pub db_views: FxHashMap<String, String>,
    /// Pages already prefetched from a sidebar hover this session.
    pub prefetched: FxHashSet<String>,
    /// App-clock time of each page's last full load (stale-while-revalidate on open).
    pub page_loaded_at: FxHashMap<String, f64>,
    /// When each database (block id) was last queried (stale-while-revalidate).
    pub db_queried_at: FxHashMap<String, std::time::Instant>,
    pub sidebar_requested: FxHashSet<String>,
    pub page_errors: FxHashMap<String, String>,
    /// The active page's flattened blocks, refreshed in poll when the
    /// records, the active page or the toggles change.
    pub flattened: Vec<crate::page_host::FlatBlock>,
    pub flattened_key: (u64, Option<String>, u64),
    /// Bumped on every toggle change so the flattened list can react.
    pub toggles_version: u64,
    pub onboarding: OnboardingState,
    /// A note shown on the onboarding screen (e.g. "session expired").
    pub onboarding_note: Option<String>,
    /// The worker-to-UI event channel and the waker that wakes `poll`.
    pub events_tx: Option<Sender<AppEvent>>,
    pub events: Option<Receiver<AppEvent>>,
    pub waker: Option<rune::Waker>,
    /// Held Cmd (for Cmd-click opens in a new tab), from App::on_modifiers.
    pub cmd_held: bool,
    /// The main window or the reduced second one (see windows.rs).
    pub role: crate::windows::Role,
    /// A tab dragged in another window hovers this strip: where it shows and would land.
    pub incoming: Option<crate::titlebar::Incoming>,
    /// The tab strip's last layout (written by the view, read by tab drags).
    pub tab_geo: std::cell::RefCell<crate::titlebar::TabGeo>,
}

/// Milliseconds since the epoch, for transactions and edited-time touches.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The kv key holding every workspace's tab strip (a map from space id to snapshot). The
/// older "tabs" key holds a strip not tied to a workspace yet.
pub const TABS_BY_SPACE: &str = "tabs_by_space";

/// Seconds since the epoch, for cookie expiry checks.
pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// How long an acknowledged record waits at most for a server copy that matches it.
pub const AWAITING_REFRESH_LIMIT: std::time::Duration = std::time::Duration::from_secs(20);

impl AppState {
    pub fn new() -> AppState {
        AppState::default()
    }

    /// The session's user id, if signed in.
    pub fn user_id(&self) -> Option<&str> {
        self.session
            .as_ref()
            .map(|session| session.user_id.as_str())
    }

    /// Everything the editor needs to build actions in handlers.
    pub fn edit_context(&self) -> EditContext {
        EditContext::new(
            self.active_space.clone().unwrap_or_default(),
            self.user_id().unwrap_or_default().to_owned(),
            self.client_id.clone().unwrap_or_else(ClientId::new),
            now_ms(),
        )
    }

    /// The kill switch or a dead session locks editing.
    pub fn read_only(&self) -> bool {
        self.wq.is_read_only() || self.wq.needs_login()
    }

    /// A Notion page can be locked (format.block_locked): viewable, not editable.
    pub fn page_locked(&self, page_id: &str) -> bool {
        self.records.get("block", page_id).is_some_and(|record| {
            record.value["format"]["block_locked"].as_bool() == Some(true)
        })
    }

    /// Editing an open page is disabled by the kill switch/dead session or a lock.
    pub fn editor_read_only(&self) -> bool {
        self.read_only()
            || self
                .tabs
                .active_tab()
                .and_then(|tab| tab.current())
                .is_some_and(|entry| self.page_locked(entry.location.page_id()))
    }

    /// True when the session expires within 14 days (spec 3.5).
    pub fn session_expiring(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.expires_within(now_secs(), 14 * 24 * 3600))
    }

    /// The active workspace's space_view record id.
    pub fn active_space_view_id(&self) -> Option<&str> {
        self.spaces
            .iter()
            .find(|space| Some(&space.id) == self.active_space.as_ref())
            .and_then(|space| space.space_view_id.as_deref())
    }

    /// The editor lens the editor contract calls back into (active tab).
    pub fn editor_lens(s: &mut AppState) -> EditorMut<'_> {
        let ctx = s.edit_context();
        let env = EditorEnvOwned {
            ctx,
            toggles_open: s.toggles_open.clone(),
            read_only: s.editor_read_only(),
        };
        let records = &mut *s.records;
        let editor = match s.tabs.active_tab_mut() {
            Some(tab) => &mut tab.editor,
            None => unreachable!("tabs always hold a placeholder editor"),
        };
        EditorMut {
            editor,
            records,
            env,
        }
    }

    /// Persists the tab strip (history + cursor, with the active entry's
    /// scroll) into the store's kv.
    pub fn persist_tabs(&mut self) {
        self.tabs.save_active_scroll();
        // The second window's tabs are saved by the main window, after its own.
        if self.role.is_second() {
            crate::windows::second_tabs_changed(self);
            return;
        }
        let Some(store) = self.store.as_ref().map(|store| store.handle().clone()) else {
            return;
        };
        let mut current = self.tabs.snapshot();
        // The second window's tabs are saved too (after these), so a quit keeps them: they
        // come back in the main window on the next launch.
        for moved in crate::windows::second_tabs_for(self.tabs_space.as_deref()) {
            current.entries.push((moved.entries, moved.cursor));
            current.pinned.resize(current.entries.len() - 1, false);
            current.pinned.push(false);
        }
        match self.tabs_space.as_deref() {
            // Every workspace's strip in one value, so the startup worker reads them all and
            // a switch never touches the store on the UI thread.
            Some(space) => {
                let mut all: std::collections::BTreeMap<&str, &crate::tabs::TabsSnapshot> =
                    self.parked_tabs.iter().map(|(id, tabs)| (id.as_str(), tabs)).collect();
                all.insert(space, &current);
                store.kv_set(TABS_BY_SPACE, &serde_json::to_string(&all).unwrap_or_default());
            }
            None => store.kv_set("tabs", &serde_json::to_string(&current).unwrap_or_default()),
        }
    }

    /// The app is ending (window closed, ⌘Q, update restart): saves the tab strip and waits
    /// until the store has committed everything queued. Rune ends the process with a fast exit
    /// that drops nothing, so writes still waiting in the store's batch would be lost (tabs and
    /// pins reset on the next launch).
    pub fn save_for_exit(&mut self) {
        self.persist_tabs();
        if let Some(store) = self.store.as_ref()
            && let Err(error) = store.flush()
        {
            log::warn!("store flush on exit failed: {error}");
        }
    }

    /// Makes `tabs` the active workspace's: when they belong to another workspace, they are
    /// parked under that one and the active workspace's own strip (tabs, history, pins,
    /// scroll) comes back, or one empty tab. Tabs not yet tied to a workspace (first launch,
    /// snapshots from older versions) become the active workspace's. Returns whether the
    /// strip was replaced.
    pub fn adopt_space_tabs(&mut self) -> bool {
        let Some(space) = self.active_space.clone() else { return false };
        if self.tabs_space.as_deref() == Some(space.as_str()) {
            return false;
        }
        // Remember the workspace, so the next launch restores its strip straight away instead
        // of starting from the legacy one (which would then overwrite the saved strip).
        if let Some(store) = self.store.as_ref().map(|store| store.handle().clone()) {
            store.kv_set("active_space", &serde_json::to_string(&space).unwrap_or_default());
            store.kv_delete("tabs");
        }
        if self.tabs_space.is_none() {
            // The workspace's own saved strip wins over a legacy one (launched without a
            // remembered workspace); only a workspace without one adopts the legacy tabs.
            if let Some(own) = self.parked_tabs.remove(&space) {
                self.tabs = Tabs::restore(own);
                self.tabs_space = Some(space);
                self.persist_tabs();
                return true;
            }
            self.tabs_space = Some(space);
            self.persist_tabs();
            return false;
        }
        self.tabs.save_active_scroll();
        if let Some(old) = self.tabs_space.take() {
            self.parked_tabs.insert(old, self.tabs.snapshot());
        }
        self.tabs = self.parked_tabs.remove(&space).map(Tabs::restore).unwrap_or_default();
        if self.tabs.tabs.is_empty() {
            self.tabs.new_tab();
        }
        self.tabs_space = Some(space);
        self.tab_menu = None;
        self.tab_drag = None;
        self.row_menu = None;
        self.db_menu = None;
        self.db_value_edit = None;
        self.persist_tabs();
        true
    }

    pub(crate) fn track_pending(&mut self, transaction: &serde_json::Value) {
        let Some(id) = transaction["id"].as_str() else { return };
        let mut touched = FxHashSet::default();
        for op in transaction["operations"].as_array().into_iter().flatten() {
            for pointer in std::iter::once(&op["pointer"]).chain(op["additionalUpdatedPointers"].as_array().into_iter().flatten()) {
                if let (Some(table), Some(id)) = (pointer["table"].as_str(), pointer["id"].as_str()) {
                    touched.insert((table.to_owned(), id.to_owned()));
                }
            }
            if let Some(id) = op["args"]["targetBlockId"].as_str() { touched.insert(("block".into(), id.into())); }
        }
        self.pending_writes.insert(id.to_owned(), touched);
    }

    /// Cache rebuild: the response's records replace the local ones (memory and store)
    /// whatever their version, except records with unacknowledged local writes.
    /// Returns the replaced block ids.
    pub fn replace_records(&mut self, response: &serde_json::Value) -> Vec<String> {
        let mut protected: FxHashSet<(String, String)> = self.pending_writes.values().flat_map(|p| p.iter().cloned()).collect();
        protected.extend(self.awaiting_refresh.keys().cloned());
        let inputs = crate::sync::apply::replace_protected(&mut self.records, response, &protected);
        let blocks = inputs.iter().filter(|i| i.table_name == "block").map(|i| i.id.clone()).collect();
        if let Some(store) = self.store.as_ref().map(|store| store.handle().clone()) {
            store.replace_records(inputs);
        }
        blocks
    }

    /// Merges a response's record maps (only what is newer), persists the
    /// merged records and bumps the tracked version. Returns how many
    /// records changed; 0 leaves the tracked version untouched.
    pub fn merge_records(&mut self, response: &serde_json::Value) -> usize {
        self.merge_records_changed(response).0
    }

    /// `merge_records` that also returns the ids of the blocks that changed, so every
    /// editor can drop their layouts (nested blocks included, not just the page's children).
    pub fn merge_records_changed(&mut self, response: &serde_json::Value) -> (usize, Vec<String>) {
        let pending: FxHashSet<_> = self.pending_writes.values().flat_map(|p| p.iter().cloned()).collect();
        let (forced, forced_blocks) = self.replace_forced(response, &pending);
        let incoming = RecordMap::from_response(response);
        self.awaiting_refresh.retain(|(table, id), since| {
            if pending.contains(&(table.clone(), id.clone())) { return true; }
            // Never hold a record back for good: a remote edit right after ours would
            // otherwise keep it from ever matching.
            if since.elapsed() > AWAITING_REFRESH_LIMIT { return false; }
            let (Some(local), Some(remote)) = (self.records.get(table, id), incoming.get(table, id)) else { return true };
            if remote.version < local.version { return true; }
            if table == "block" {
                let local_block = self.records.block(id).expect("block exists");
                let remote_block = incoming.block(id).expect("block exists");
                let local_text = local_block.crdt();
                let remote_text = remote_block.crdt();
                // An older copy can show the same characters but miss acknowledged
                // formatting or deletions; merging it would drop them locally, and the
                // next edit would reuse a counter Notion already holds (issue #5).
                if let (Ok(local_text), Ok(remote_text)) = (&local_text, &remote_text)
                    && !remote_text.covers(local_text) { return true; }
                let local_title = local_text.map(|t| t.visible_text()).unwrap_or_else(|_| local_block.title());
                let remote_title = remote_text.map(|t| t.visible_text()).unwrap_or_else(|_| remote_block.title());
                if local_title != remote_title { return true; }
                for key in ["type", "alive", "content"] {
                    if let Some(value) = local.value.get(key) {
                        if remote.value.get(key) != Some(value) { return true; }
                    }
                }
            } else if table == "space_view" {
                if let Some(pages) = local.value.get("private_pages") {
                    if remote.value.get("private_pages") != Some(pages) { return true; }
                }
            }
            false
        });
        let mut protected = pending;
        protected.extend(self.awaiting_refresh.keys().cloned());
        let inputs = crate::sync::apply::merge_changed_protected(&mut self.records, response, &protected);
        let count = inputs.len() + forced;
        if count == 0 {
            return (0, Vec::new());
        }
        let mut blocks: Vec<String> = inputs.iter().filter(|i| i.table_name == "block").map(|i| i.id.clone()).collect();
        blocks.extend(forced_blocks);
        if let Some(store) = self.store.as_ref().map(|store| store.handle().clone()) {
            store.put_records(inputs);
        }
        (count, blocks)
    }

    /// Replace the records of `force_refresh` that `response` carries and that have no
    /// unacknowledged writes left, whatever their version. Returns how many were replaced
    /// and the replaced block ids.
    fn replace_forced(&mut self, response: &serde_json::Value, pending: &FxHashSet<(String, String)>) -> (usize, Vec<String>) {
        if self.force_refresh.is_empty() {
            return (0, Vec::new());
        }
        let mut others = FxHashSet::default();
        let mut forced = Vec::new();
        for map in crate::sync::apply::record_maps(response) {
            for (table, rows) in map.as_object().into_iter().flatten() {
                for (id, entry) in rows.as_object().into_iter().flatten() {
                    let key = (table.clone(), id.clone());
                    let has_value = entry.get("value").is_some_and(|layer| layer.get("value").unwrap_or(layer).is_object());
                    if has_value && self.force_refresh.contains(&key) && !pending.contains(&key) {
                        forced.push(key);
                    } else {
                        others.insert(key);
                    }
                }
            }
        }
        if forced.is_empty() {
            return (0, Vec::new());
        }
        for key in &forced {
            self.force_refresh.remove(key);
            self.awaiting_refresh.remove(key);
        }
        let inputs = crate::sync::apply::replace_protected(&mut self.records, response, &others);
        let blocks = inputs.iter().filter(|i| i.table_name == "block").map(|i| i.id.clone()).collect();
        let count = inputs.len();
        if let Some(store) = self.store.as_ref().map(|store| store.handle().clone()) {
            store.replace_records(inputs);
        }
        (count, blocks)
    }
}

#[cfg(test)]
mod pending_merge_tests {
    use super::*;
    use notion_model::{actions, ClientId, CrdtText, EditContext, Pointer, Record};
    use serde_json::json;

    #[test]
    fn new_page_title_survives_older_poll_until_ack_and_resync() {
        let mut state = AppState::new();
        let ctx = EditContext::new("space", "user", ClientId::from("client"), 1);
        state.records.insert(Pointer::block("parent", "space"), Record::new(json!({
            "id":"parent","type":"page","content":[],"version":1,
            "crdt_data":CrdtText::for_block_property("parent", "title").to_data()
        }), None));
        let create = actions::create_page(&state.records, &ctx, actions::PageDestination::Child { parent_id:"parent" }, "").unwrap();
        let id = match &create.caret { notion_model::CaretHint::Page(id) => id.clone(), _ => panic!("page") };
        create.apply(&mut state.records).unwrap();
        for tx in create.transactions() { state.track_pending(&serde_json::to_value(tx).unwrap()); }
        let title = actions::type_text(&state.records, &ctx, &id, 0, "Meeting notes").unwrap();
        title.apply(&mut state.records).unwrap();
        for tx in title.transactions() { state.track_pending(&serde_json::to_value(tx).unwrap()); }
        let enter = actions::enter(&state.records, &ctx, &id, "Meeting notes".len(), false).unwrap();
        let child = match &enter.caret { notion_model::CaretHint::Text { block_id, .. } => block_id.clone(), _ => panic!("child") };
        enter.apply(&mut state.records).unwrap();
        for tx in enter.transactions() { state.track_pending(&serde_json::to_value(tx).unwrap()); }
        let body = actions::type_text(&state.records, &ctx, &child, 0, &"x".repeat(30)).unwrap();
        body.apply(&mut state.records).unwrap();
        for tx in body.transactions() { state.track_pending(&serde_json::to_value(tx).unwrap()); }
        state.tabs.open(crate::tabs::Location::Page(id.clone()));
        state.tabs.open(crate::tabs::Location::Page("parent".into()));
        state.tabs.open(crate::tabs::Location::Page(id.clone()));
        let instance = CrdtText::for_block_property(&id, "title").text_instance_id;
        assert_eq!(title.transaction.operations[0].args["textInstanceId"], instance);
        let old = json!({"recordMap":{"block":{(&id):{"value":{"value":{
            "id":id,"type":"page","version":20,"properties":{"title":[]},
            "crdt_data":CrdtText::for_block_property(&id, "title").to_data()
        }}}}}});
        state.merge_records(&old);
        assert_eq!(state.records.block(&id).unwrap().title(), "Meeting notes");
        assert_eq!(state.records.block(&id).unwrap().crdt().unwrap().visible_text(), "Meeting notes");
        assert_eq!(state.records.block(&child).unwrap().crdt().unwrap().visible_text(), "x".repeat(30));
        // The current local record is shared by sidebar and editor. After the
        // server acknowledges, its matching authoritative record can merge.
        let mut synced = state.records.get("block", &id).unwrap().value.clone();
        synced["version"] = json!(21);
        state.pending_writes.clear();
        state.awaiting_refresh.insert(("block".into(), id.clone()), std::time::Instant::now());
        state.merge_records(&old);
        assert_eq!(state.records.block(&id).unwrap().title(), "Meeting notes");
        state.merge_records(&json!({"recordMap":{"block":{(&id):{"value":{"value":synced}}}}}));
        assert_eq!(state.records.block(&id).unwrap().title(), "Meeting notes");
        assert_eq!(state.records.block(&id).unwrap().crdt().unwrap().visible_text(), "Meeting notes");
    }

    fn block_response(id: &str, version: u64, text: &CrdtText) -> serde_json::Value {
        json!({"recordMap":{"block":{(id):{"value":{"value":{
            "id":id,"type":"text","version":version,"alive":true,"crdt_data":text.to_data()
        }}}}}})
    }

    /// Issue #5: after the bold was acknowledged, an older server copy (same characters,
    /// no bold) must not replace it; the next character would reuse the marker's counter.
    #[test]
    fn acknowledged_formatting_survives_an_older_copy_with_the_same_text() {
        let mut state = AppState::new();
        let client = ClientId::from("client");
        let mut text = CrdtText::for_block_property("b", "title");
        text.insert_text(&client, 0, "Jesus musste").unwrap();
        state.records.insert(Pointer::block("b", "space"), Record::new(json!({
            "id":"b","type":"text","version":33,"alive":true,"crdt_data":text.to_data()
        }), None));
        let typed = text.clone();
        text.add_annotation(&client, 6..12, &notion_model::Mark::Bold).unwrap();
        state.records.insert(Pointer::block("b", "space"), Record::new(json!({
            "id":"b","type":"text","version":33,"alive":true,"crdt_data":text.to_data()
        }), None));
        state.awaiting_refresh.insert(("block".into(), "b".into()), std::time::Instant::now());
        state.merge_records(&block_response("b", 34, &typed));
        assert!(state.records.block("b").unwrap().crdt().unwrap().spans().iter().any(|span| span.mark == notion_model::Mark::Bold));
        assert!(state.awaiting_refresh.contains_key(&("block".into(), "b".into())));
        state.merge_records(&block_response("b", 35, &text));
        assert!(state.awaiting_refresh.is_empty());
    }

    /// Issues #5/#6: a rejected change stays in the local copy, whose version did not move;
    /// the server copy after the rejection replaces it even at the same version.
    #[test]
    fn a_rejected_change_is_replaced_by_the_server_copy_of_the_same_version() {
        let mut state = AppState::new();
        let client = ClientId::from("client");
        let mut server = CrdtText::for_block_property("b", "title");
        server.insert_text(&client, 0, "Jesus").unwrap();
        let mut local = server.clone();
        local.insert_text(&client, 5, " rejected").unwrap();
        state.records.insert(Pointer::block("b", "space"), Record::new(json!({
            "id":"b","type":"text","version":34,"alive":true,"crdt_data":local.to_data()
        }), None));
        state.merge_records(&block_response("b", 34, &server));
        assert_eq!(state.records.block("b").unwrap().crdt().unwrap().visible_text(), "Jesus rejected");
        state.force_refresh.insert(("block".into(), "b".into()));
        state.pending_writes.insert("later".into(), [("block".to_owned(), "b".to_owned())].into_iter().collect());
        state.merge_records(&block_response("b", 34, &server));
        assert_eq!(state.records.block("b").unwrap().crdt().unwrap().visible_text(), "Jesus rejected", "waits for later writes");
        state.pending_writes.clear();
        let (count, blocks) = state.merge_records_changed(&block_response("b", 34, &server));
        assert_eq!((count, blocks), (1, vec!["b".to_owned()]));
        assert_eq!(state.records.block("b").unwrap().crdt().unwrap().visible_text(), "Jesus");
        assert!(state.force_refresh.is_empty());
    }

    #[test]
    fn merged_records_reach_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = AppState::new();
        state.store = Some(notion_store::Store::open(dir.path()).unwrap());
        let response = json!({"recordMap":{"block":{"b1":{"spaceId":"s","value":{"value":{"id":"b1","version":3,"type":"page"},"role":"editor"}}}}});
        assert_eq!(state.merge_records(&response), 1);
        let store = state.store.as_ref().unwrap().handle().clone();
        store.flush().unwrap();
        assert_eq!(store.load_all_records().unwrap().len(), 1);
    }

    #[test]
    fn exit_commits_tabs_and_pins_before_the_process_ends() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = AppState::new();
        state.store = Some(notion_store::Store::open(dir.path()).unwrap());
        state.tabs_space = Some("space".into());
        state.tabs.open(crate::tabs::Location::Page("a".into()));
        state.tabs.open_new(crate::tabs::Location::Page("b".into()));
        state.tabs.set_pinned(1, true);
        state.save_for_exit();
        // Read straight from disk, as the next launch does: nothing may still wait in the batch.
        let json = state.store.as_ref().unwrap().handle().kv_get(TABS_BY_SPACE).unwrap().unwrap();
        let all: std::collections::BTreeMap<String, crate::tabs::TabsSnapshot> = serde_json::from_str(&json).unwrap();
        let restored = Tabs::restore(serde_json::from_str(&serde_json::to_string(&all["space"]).unwrap()).unwrap());
        assert_eq!(restored.tabs.len(), 2);
        assert!(restored.tabs[0].pinned);
        assert_eq!(restored.tabs[0].current().unwrap().location, crate::tabs::Location::Page("b".into()));
        assert_eq!(restored.active, 0, "the pinned tab was active and stays so");
    }

    /// A launch without a remembered workspace starts from the legacy strip; once the workspace
    /// is known its own saved strip comes back instead of being overwritten by the legacy one,
    /// and the workspace is remembered for the next launch.
    #[test]
    fn saved_workspace_strip_beats_a_stale_legacy_one() {
        use crate::tabs::Location;
        let dir = tempfile::tempdir().unwrap();
        let mut state = AppState::new();
        state.store = Some(notion_store::Store::open(dir.path()).unwrap());
        let mut saved = Tabs::default();
        saved.open(Location::Page("a".into()));
        saved.open_new(Location::Page("b".into()));
        saved.set_pinned(1, true);
        state.parked_tabs.insert("space".into(), saved.snapshot());
        state.tabs = Tabs::default();
        state.tabs.open(Location::Page("stale".into()));
        state.active_space = Some("space".into());

        assert!(state.adopt_space_tabs(), "the strip was replaced");
        let ids: Vec<_> = state.tabs.tabs.iter().map(|t| t.current().unwrap().location.page_id().to_owned()).collect();
        assert_eq!(ids, ["b", "a"]);
        assert!(state.tabs.tabs[0].pinned);

        state.save_for_exit();
        let store = state.store.as_ref().unwrap().handle().clone();
        assert_eq!(store.kv_get("active_space").unwrap().as_deref(), Some("\"space\""));
        assert_eq!(store.kv_get("tabs").unwrap(), None, "the legacy strip is gone");
    }
}
