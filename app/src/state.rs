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
    pub records: Vec<notion_store::RecordRow>,
    pub tabs_json: Option<String>,
    pub toggles: Vec<notion_store::ToggleEntry>,
    pub pending: usize,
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

#[derive(Default)]
pub struct AppState {
    pub phase: Phase,
    pub session: Option<Session>,
    pub store: Option<Store>,
    /// One record map for the signed-in user, all workspaces.
    pub records: Tracked<RecordMap>,
    pub client_id: Option<ClientId>,
    /// Locally stored open toggles (persisted per user).
    pub toggles_open: FxHashSet<String>,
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
    pub quick_find: QuickFind,
    pub icons: crate::icon_view::IconCache,
    pub toasts: Toasts,
    /// The write path's mode machine + pending count.
    pub wq: crate::sync::Wq,
    pub sync: crate::sync::SyncEngine,
    /// Database view state per collection_view block id.
    pub db: FxHashMap<String, DbState>,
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

    /// Merges a response's record maps (only what is newer), persists the
    /// merged records and bumps the tracked version. Returns how many
    /// records changed; 0 leaves the tracked version untouched.
    pub fn merge_records(&mut self, response: &serde_json::Value) -> usize {
        let inputs = crate::sync::apply::merge_changed(&mut self.records, response);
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
