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
    pub tabs_json: Option<String>,
    /// Cached database query results (row ids per view), see `db_rows_cache`.
    pub db_rows_json: Option<String>,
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
    /// A running cache rebuild of a page and its subpages.
    pub rebuild: Option<Rebuild>,
    /// When the last write was acknowledged or the last poll landed.
    pub last_synced_at: Option<std::time::SystemTime>,
    pub quick_find: QuickFind,
    pub icons: crate::icon_view::IconCache,
    pub toasts: Toasts,
    /// Over-the-air updates (check, staged release, titlebar button).
    pub updater: crate::updater::Updater,
    /// The write path's mode machine + pending count.
    pub wq: crate::sync::Wq,
    /// Records protected from stale responses until their local writes settle.
    pub pending_writes: FxHashMap<String, FxHashSet<(String, String)>>,
    /// Acknowledged records remain protected until a matching server snapshot arrives.
    pub awaiting_refresh: FxHashSet<(String, String)>,
    pub sync: crate::sync::SyncEngine,
    /// Database view state per collection_view block id.
    pub db: FxHashMap<String, DbState>,
    pub db_menu: Option<crate::db::interactions::Menu>,
    pub db_value_edit: Option<crate::db::edit::ValueEditor>,
    pub db_undo: Option<Vec<notion_model::Operation>>,
    /// Last known rows per database view ("block:view"), persisted, so a database shows its
    /// rows at once after a restart while the query refreshes them.
    pub db_rows_cache: FxHashMap<String, Vec<String>>,
    /// Pages already prefetched from a sidebar hover this session.
    pub prefetched: FxHashSet<String>,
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
}

/// Milliseconds since the epoch, for transactions and edited-time touches.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Seconds since the epoch, for cookie expiry checks.
pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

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
            read_only: s.read_only(),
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
        let Some(store) = self.store.as_ref().map(|store| store.handle().clone()) else {
            return;
        };
        let snapshot = serde_json::to_string(&self.tabs.snapshot()).unwrap_or_default();
        store.kv_set("tabs", &snapshot);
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
        protected.extend(self.awaiting_refresh.iter().cloned());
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
        let pending: FxHashSet<_> = self.pending_writes.values().flat_map(|p| p.iter().cloned()).collect();
        let incoming = RecordMap::from_response(response);
        self.awaiting_refresh.retain(|(table, id)| {
            if pending.contains(&(table.clone(), id.clone())) { return true; }
            let (Some(local), Some(remote)) = (self.records.get(table, id), incoming.get(table, id)) else { return true };
            if remote.version < local.version { return true; }
            if table == "block" {
                let local_block = self.records.block(id).expect("block exists");
                let remote_block = incoming.block(id).expect("block exists");
                let local_title = local_block.crdt().map(|t| t.visible_text()).unwrap_or_else(|_| local_block.title());
                let remote_title = remote_block.crdt().map(|t| t.visible_text()).unwrap_or_else(|_| remote_block.title());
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
        protected.extend(self.awaiting_refresh.iter().cloned());
        let inputs = crate::sync::apply::merge_changed_protected(&mut self.records, response, &protected);
        let count = inputs.len();
        if count == 0 {
            return 0;
        }
        if let Some(store) = self.store.as_ref().map(|store| store.handle().clone()) {
            store.put_records(inputs);
        }
        count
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
        state.awaiting_refresh.insert(("block".into(), id.clone()));
        state.merge_records(&old);
        assert_eq!(state.records.block(&id).unwrap().title(), "Meeting notes");
        state.merge_records(&json!({"recordMap":{"block":{(&id):{"value":{"value":synced}}}}}));
        assert_eq!(state.records.block(&id).unwrap().title(), "Meeting notes");
        assert_eq!(state.records.block(&id).unwrap().crdt().unwrap().visible_text(), "Meeting notes");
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
}
