//! Session flow: onboarding screen, the native login window, the paste-a-
//! token fallback, and the startup worker that turns a session into a ready
//! app (store open, cached records, tabs, spaces).

use crate::state::{AppEvent, AppState, Phase, StartupData};
use notion_api::keychain;
use notion_api::session::Session;
use notion_store::{Store, StoreHandle};
use notion_ui::icons;
use rune::{Color, Cx, El, Tx, col, row, text};
use std::sync::Arc;

/// The onboarding screen's fields and state.
#[derive(Default)]
pub struct OnboardingState {
    pub token: rune::TextEdit,
    pub user_id: rune::TextEdit,
    pub error: Option<String>,
    /// A login window or the startup worker is in flight.
    pub busy: bool,
    /// The advanced cookie/token form is opt-in; browser login is the primary path.
    pub show_token: bool,
}

impl AppState {
    // ------------------------------------------------------------------
    // Entry points from the onboarding screen.
    // ------------------------------------------------------------------

    /// "Log in with Notion": opens the native WKWebView login window on the
    /// main thread (where handlers run). Its completion fires on the main
    /// thread too and only sends into the event channel, so the UI thread
    /// never blocks.
    pub fn start_login(&mut self) {
        self.onboarding.busy = true;
        self.onboarding.error = None;
        let Some((tx, waker)) = self.events_tx.clone().zip(self.waker.clone()) else {
            return;
        };
        notion_api::auth::login::open_login_window(Box::new(move |result| {
            let _ = tx.send(AppEvent::LoginDone(result));
            waker();
        }));
    }

    /// The paste-a-token fallback: token_v2 + user id, then the same flow.
    pub fn start_with_pasted_token(&mut self, tx: &mut Tx) {
        let token = self.onboarding.token.text.trim().to_owned();
        let user_id = self.onboarding.user_id.text.trim().to_owned();
        if token.is_empty() || user_id.is_empty() {
            self.onboarding.error = Some("Both token_v2 and user id are required".to_owned());
            tx.instant();
            return;
        }
        self.onboarding.busy = true;
        self.onboarding.error = None;
        self.begin_with_session(Session::new(token, user_id), tx);
    }

    /// App start (on_ready): read the keychain on a worker; a session
    /// continues the normal startup, none shows onboarding.
    pub fn start_from_keychain(&mut self, _tx: &mut Tx) {
        let Some((tx, waker)) = self.events_tx.clone().zip(self.waker.clone()) else {
            return;
        };
        std::thread::Builder::new()
            .name("notion-startup".into())
            .spawn(move || {
                crate::fonts::prepare_editor_fonts();
                let stored = match crate::live::session() {
                    Some(live) => live.map(Some).map_err(|e| notion_api::Error::Keychain(e)),
                    None => keychain::load_session(),
                };
                match stored {
                    // Straight on to the store in this thread: no round trip through the UI
                    // thread, and no keychain write for a session that is already stored.
                    Ok(Some(session)) => {
                        let _ = tx.send(AppEvent::SessionRestored(session.clone()));
                        let _ = tx.send(load_startup(session));
                    }
                    Ok(None) => {
                        let _ = tx.send(AppEvent::NoSession);
                    }
                    Err(err) => {
                        let _ = tx.send(AppEvent::StartupFailed(format!("Keychain error: {err}")));
                    }
                }
                waker();
            })
            .expect("startup thread");
    }

    /// A session exists (fresh login, pasted token): save it on a worker,
    /// load the cached world, then switch to Ready.
    pub fn begin_with_session(&mut self, session: Session, tx: &mut Tx) {
        self.icons.clear();
        self.images.clear();
        self.image_viewer = None;
        self.files.clear();
        self.session = Some(session.clone());
        self.phase = Phase::Launching;
        self.onboarding_note = None;
        tx.instant();
        spawn_startup(session, self.logout_job.take(), self.events_tx.clone(), self.waker.clone());
    }

    // ------------------------------------------------------------------
    // Logout (workspace menu): wipe store + keychain, back to onboarding.
    // ------------------------------------------------------------------

    pub fn logout(&mut self, tx: &mut Tx) {
        crate::activity::log("Logged out");
        self.phase = Phase::Onboarding;
        self.session = None;
        self.pending_writes.clear();
        self.awaiting_refresh.clear();
        self.force_refresh.clear();
        self.waiting_uploads.clear();
        self.onboarding_note = None;
        self.onboarding.busy = false;
        self.tabs = crate::tabs::Tabs::default();
        self.spaces.clear();
        self.icons.clear();
        self.images.clear();
        self.image_viewer = None;
        self.files.clear();
        self.sidebar_requested.clear();
        self.page_errors.clear();
        self.active_space = None;
        self.tabs_space = None;
        self.parked_tabs.clear();
        self.sidebar = crate::sidebar_tree::Sidebar::default();
        self.db.clear();
        self.db_views.clear();
        self.wq.step(crate::sync::WqEvent::Logout);
        self.sync.disconnect();
        // Sign the login web view out too, or the next login would reuse its session.
        #[cfg(target_os = "macos")]
        notion_api::auth::login::clear_login_data();
        // Wipe keychain + store off the UI thread.
        if let Some(store) = self.store.take() {
            self.logout_job = std::thread::Builder::new()
                .name("notion-logout".into())
                .spawn(move || {
                    let _ = keychain::delete_session();
                    let _ = store.wipe_all();
                })
                .ok();
        }
        tx.instant();
    }

    // ------------------------------------------------------------------
    // Startup worker result.
    // ------------------------------------------------------------------

    /// The startup worker finished: wire the engine and switch to Ready.
    pub fn finish_startup(&mut self, data: StartupData, tx: &mut Tx) {
        self.session = Some(data.session.clone());
        self.store = Some(data.store);
        self.phase = Phase::Ready;
        self.client_id = Some(notion_model::ClientId::new());

        // Records from cache, parsed on the worker.
        self.records.absorb(data.records);
        // Toggles.
        for entry in data.toggles {
            if entry.open {
                self.toggles_open.insert(entry.block_id);
            }
        }
        if let Some(json) = data.db_rows_json
            && let Ok(cache) = serde_json::from_str(&json)
        {
            self.db_rows_cache = cache;
        }
        if let Some(json) = data.db_views_json
            && let Ok(views) = serde_json::from_str(&json)
        {
            self.db_views = views;
        }
        // Tabs: the last workspace comes back with its own strip, the others wait in
        // `parked_tabs`. A legacy strip is adopted by whichever workspace ends up active
        // (`adopt_space_tabs`).
        self.active_space = data.active_space;
        self.parked_tabs = data
            .tabs_by_space_json
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default();
        let own = self.active_space.as_ref().and_then(|space| self.parked_tabs.remove(space));
        if let Some(snapshot) = own {
            self.tabs = crate::tabs::Tabs::restore(snapshot);
            self.tabs_space = self.active_space.clone();
        } else if let Some(json) = data.tabs_json
            && let Ok(snapshot) = serde_json::from_str::<crate::tabs::TabsSnapshot>(&json)
        {
            self.tabs = crate::tabs::Tabs::restore(snapshot);
        }
        if self.tabs.tabs.is_empty() {
            self.tabs.new_tab();
        }

        // Client + worker pool + write pump.
        let client = Arc::new(notion_api::Client::new(data.session, data.version));
        let store = self
            .store
            .as_ref()
            .map(|store| store.handle().clone())
            .expect("store open");
        let waker = self.waker.clone().expect("waker attached in setup");
        self.sync.connect(client, store, waker);
        for value in &data.pending { self.track_pending(value); }
        if !data.pending.is_empty() {
            self.wq.pending = data.pending.len();
            if let Some(pump) = self.sync.pump() {
                pump.resend_pending();
            }
        }
        // A re-login (session expired, kept queue) puts the machine back
        // online and resends whatever waited.
        if self.wq.needs_login() {
            let _ = self.wq.step(crate::sync::WqEvent::LoginRestored);
            if let Some(pump) = self.sync.pump() {
                pump.resend_pending();
            }
        }
        // Stale-while-revalidate: show the cache, refresh from the server.
        self.refresh_spaces();
        self.sync.submit_spaces_initial();
        crate::session::refresh_client_version(
            self.store
                .as_ref()
                .map(|s| s.handle().clone())
                .expect("store"),
        );
        // Draw the restored page at its remembered scroll height on the first frame,
        // instead of at the top and then jumping down.
        self.restore_active_scroll(tx);
        self.open_current_page(tx);
        crate::live::open(self, tx);
        tx.instant();
    }

    /// Spaces are in the record map after getSpacesInitial; rebuild the
    /// workspace list and keep the active one valid.
    /// Returns whether the tab strip was replaced by another workspace's (the caller loads
    /// the new active page).
    pub fn refresh_spaces(&mut self) -> bool {
        let user_id = self.user_id().unwrap_or_default().to_owned();
        let mut spaces = Vec::new();
        // user_root.space_view_pointers lists every workspace's view.
        if let Some(root) = self.records.get("user_root", &user_id) {
            for pointer in root.value["space_view_pointers"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let Some(view_id) = pointer["id"].as_str() else {
                    continue;
                };
                let space_id = pointer["spaceId"].as_str().map(str::to_owned).or_else(|| {
                    self.records
                        .get("space_view", view_id)
                        .and_then(|view| view.space_id().map(str::to_owned))
                });
                let Some(space_id) = space_id else { continue };
                if left_space(&root.value, &space_id)
                    || !member_space(&self.records, view_id, &space_id)
                {
                    continue;
                }
                let space = self.records.space(&space_id);
                spaces.push(crate::state::SpaceInfo {
                    name: space
                        .and_then(|s| s.name())
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned)
                        .unwrap_or_else(|| short_space_id(&space_id)),
                    icon: space.and_then(|s| s.icon()).map(str::to_owned),
                    id: space_id,
                    space_view_id: Some(view_id.to_owned()),
                });
            }
        }
        if self.records.get("user_root", &user_id).is_none() {
            // No user_root (unusual): fall back to every space_view record.
            let views: Vec<(String, String)> = self
                .records
                .table("space_view")
                .filter_map(|(id, record)| {
                    record
                        .space_id()
                        .map(|space| (id.to_owned(), space.to_owned()))
                })
                .collect();
            for (view_id, space_id) in views {
                if spaces.iter().any(|s| s.id == space_id) {
                    continue;
                }
                let space = self.records.space(&space_id);
                spaces.push(crate::state::SpaceInfo {
                    name: space
                        .and_then(|s| s.name())
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned)
                        .unwrap_or_else(|| short_space_id(&space_id)),
                    icon: space.and_then(|s| s.icon()).map(str::to_owned),
                    id: space_id,
                    space_view_id: Some(view_id),
                });
            }
        }
        self.spaces = spaces;
        // No workspaces known yet (empty cache): keep the remembered one until they load.
        if !self.spaces.is_empty()
            && !self
                .spaces
                .iter()
                .any(|s| Some(&s.id) == self.active_space.as_ref())
        {
            self.active_space = self.spaces.first().map(|s| s.id.clone());
        }
        if let Some(client) = self.sync.client.clone() {
            client.set_space_id(self.active_space.clone());
        }
        self.adopt_space_tabs()
    }
}

fn short_space_id(id: &str) -> String {
    id.chars().take(8).collect()
}

/// Notion's switcher lists the workspaces the user can see: joined ones whose space record
/// is readable. user_root also points at spaces never joined (space_view without
/// `joined`) and at guest spaces whose record holds no name (only a role); those stay out.
fn member_space(records: &notion_model::RecordMap, view_id: &str, space_id: &str) -> bool {
    // Records not loaded yet: keep the space rather than hide a real workspace.
    let unreadable = records
        .space(space_id)
        .is_some_and(|space| space.name().is_none_or(str::is_empty));
    let unjoined = records
        .get("space_view", view_id)
        .is_some_and(|view| view.value["joined"].as_bool() != Some(true));
    !unreadable && !unjoined
}

fn left_space(root: &serde_json::Value, space_id: &str) -> bool {
    root["left_spaces"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|v| v.as_str() == Some(space_id))
}

pub fn missing_spaces(records: &notion_model::RecordMap, user_id: &str) -> Vec<(String, String)> {
    let Some(root) = records.get("user_root", user_id) else {
        return Vec::new();
    };
    root.value["space_view_pointers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let view = p["id"].as_str()?;
            let space = p["spaceId"]
                .as_str()
                .or_else(|| records.get("space_view", view).and_then(|v| v.space_id()))?;
            if left_space(&root.value, space)
                || (records.get("space", space).is_some() && records.get("space_view", view).is_some())
            {
                return None;
            }
            Some((space.to_owned(), view.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod startup_tests {
    use super::*;

    fn rows(n: usize) -> Vec<notion_store::RecordRow> {
        (0..n)
            .map(|i| notion_store::RecordRow {
                table_name: if i % 10 == 0 { "collection".into() } else { "block".into() },
                id: format!("id-{i}"),
                space_id: Some("space".into()),
                version: 7,
                value_json: serde_json::json!({
                    "id": format!("id-{i}"), "version": i as u64 + 1, "type": "text", "alive": true,
                    "parent_id": "parent", "parent_table": "block", "space_id": "space",
                    "properties": {"title": [["Some text that is about one line long, like a paragraph", [["b"]]]]},
                    "content": (0..8).map(|c| format!("child-{c}")).collect::<Vec<_>>(),
                    "created_time": 1700000000000u64, "last_edited_time": 1700000000000u64,
                })
                .to_string(),
                updated_at: 0,
            })
            .collect()
    }

    #[test]
    fn cached_rows_parse_into_the_record_map() {
        for n in [3, 9000] {
            let map = parse_records(rows(n));
            assert_eq!(map.iter().count(), n);
            let record = map.get("block", "id-1").unwrap();
            assert_eq!(record.version, 2);
            assert_eq!(record.value["type"], "text");
            assert!(map.get("collection", "id-0").is_some());
        }
        // Rows that are not JSON objects are skipped.
        let mut bad = rows(2);
        bad[0].value_json = "not json".into();
        bad[1].value_json = "[1]".into();
        assert!(parse_records(bad).is_empty());
    }

    #[test]
    fn absorb_keeps_newer_local_records() {
        let mut local = notion_model::RecordMap::new();
        local.merge_response(&serde_json::json!({"block":{"a":{"value":{"value":{"id":"a","version":5}}}}}));
        local.absorb(parse_records(rows(3).into_iter().map(|mut r| { r.id = "a".into(); r }).take(1).collect()));
        assert_eq!(local.get("block", "a").unwrap().version, 5);
        local.absorb(parse_records(rows(3)));
        assert_eq!(local.get("block", "id-2").unwrap().version, 3);
    }

    /// `cargo test -p rotion --release startup_parse_timing -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn startup_parse_timing() {
        let n = 30_000;
        let input = rows(n);
        let t = std::time::Instant::now();
        let mut old = notion_model::RecordMap::new();
        for record in &input {
            let value: serde_json::Value = serde_json::from_str(&record.value_json).unwrap();
            old.merge_response(&serde_json::json!({
                record.table_name.clone(): { record.id.clone(): { "value": { "value": value }, "version": record.version } }
            }));
        }
        let ui_before = t.elapsed();
        let t = std::time::Instant::now();
        let parsed = parse_records(input);
        let worker = t.elapsed();
        let t = std::time::Instant::now();
        let mut new = notion_model::RecordMap::new();
        new.absorb(parsed);
        let ui_after = t.elapsed();
        println!("{n} records: UI thread before {ui_before:?}; now worker {worker:?} + UI thread {ui_after:?}");
    }
}

#[cfg(test)]
mod workspace_tests {
    use super::*;
    #[test]
    fn finds_missing_spaces_and_excludes_left() {
        let mut records = notion_model::RecordMap::new();
        records.merge_response(&serde_json::json!({"user_root":{"u":{"value":{"value":{"id":"u", "version":1, "left_spaces":["left"], "space_view_pointers":[{"id":"v1","spaceId":"s1"},{"id":"v2","spaceId":"s2"},{"id":"v3","spaceId":"left"}]}}}},"space":{"s1":{"value":{"value":{"id":"s1","version":1,"short_id":1}}}},"space_view":{"v1":{"value":{"value":{"id":"v1","version":1}}}}}));
        assert_eq!(
            missing_spaces(&records, "u"),
            vec![("s2".into(), "v2".into())]
        );
    }

    #[test]
    fn unjoined_and_nameless_spaces_are_hidden() {
        let mut records = notion_model::RecordMap::new();
        records.merge_response(&serde_json::json!({
            "space": {
                "named": {"value":{"value":{"id":"named","version":1,"name":"FEG"}}},
                "nameless": {"value":{"role":"reader","value":{"id":"nameless","version":1}}}
            },
            "space_view": {
                "v-joined": {"value":{"value":{"id":"v-joined","version":1,"joined":true}}},
                "v-unjoined": {"value":{"value":{"id":"v-unjoined","version":1}}}
            }
        }));
        assert!(member_space(&records, "v-joined", "named"));
        assert!(!member_space(&records, "v-joined", "nameless"));
        assert!(!member_space(&records, "v-unjoined", "named"));
        // Not loaded yet: keep it rather than hide a real workspace.
        assert!(member_space(&records, "v-later", "later"));
    }
}

/// The startup worker after a login: persist the session, then load the store. Waits for a
/// logout still wiping the previous store and keychain entry, so the wipe never lands on the
/// new session's data.
fn spawn_startup(
    session: Session,
    logout: Option<std::thread::JoinHandle<()>>,
    events: Option<crossbeam_channel::Sender<AppEvent>>,
    waker: Option<rune::Waker>,
) {
    let (Some(tx), Some(waker)) = (events, waker) else {
        return;
    };
    std::thread::Builder::new()
        .name("notion-startup".into())
        .spawn(move || {
            if let Some(logout) = logout {
                let _ = logout.join();
            }
            // Persist the session (fresh logins and re-login after expiry).
            let _ = keychain::save_session(&session);
            let _ = tx.send(load_startup(session));
            waker();
        })
        .expect("startup thread");
}

/// Everything blocking for a session (store, records, kv), off the UI thread, as one event.
fn load_startup(session: Session) -> AppEvent {
    crate::fonts::prepare_editor_fonts();
    let store = notion_store::user_dir(&session.user_id)
        .as_deref()
        .and_then(|dir| Store::open(dir).ok());
    let Some(store) = store else {
        return AppEvent::StartupFailed("Could not open local storage".into());
    };
    let handle = store.handle().clone();
    let records = parse_records(handle.load_all_records().unwrap_or_default());
    let active_space = handle
        .kv_get("active_space")
        .ok()
        .flatten()
        .and_then(|json| serde_json::from_str::<String>(&json).ok());
    let tabs_json = handle.kv_get("tabs").ok().flatten();
    let tabs_by_space_json = handle.kv_get(crate::state::TABS_BY_SPACE).ok().flatten();
    let db_rows_json = handle.kv_get("db_rows").ok().flatten();
    let db_views_json = handle.kv_get("db_views").ok().flatten();
    let toggles = handle.toggle_all().unwrap_or_default();
    let pending = handle.pending_queue().unwrap_or_default().into_iter()
        .filter_map(|row| serde_json::from_str(&row.tx_json).ok()).collect();
    let cached_version = handle.kv_get("client_version").ok().flatten();
    // Start from the cached version or the pinned fallback; the real
    // one is refreshed in the background once the app is ready.
    let version =
        cached_version.unwrap_or_else(|| notion_api::FALLBACK_CLIENT_VERSION.to_owned());
    AppEvent::StartupLoaded(Box::new(StartupData {
        session,
        version,
        store,
        records,
        tabs_json,
        tabs_by_space_json,
        active_space,
        db_rows_json,
        db_views_json,
        toggles,
        pending,
    }))
}

/// Parses the cached rows into a record map, on a few threads when there are many.
pub(crate) fn parse_records(rows: Vec<notion_store::RecordRow>) -> notion_model::RecordMap {
    fn parse(rows: &[notion_store::RecordRow]) -> notion_model::RecordMap {
        let mut map = notion_model::RecordMap::new();
        for row in rows {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&row.value_json) else {
                continue;
            };
            if !value.is_object() {
                continue;
            }
            let version = value["version"].as_u64().unwrap_or(row.version.max(0) as u64);
            map.insert(
                notion_model::Pointer::new(row.table_name.as_str(), row.id.as_str(), None),
                notion_model::Record { value, version, role: None },
            );
        }
        map
    }
    const PER_THREAD: usize = 2000;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 6);
    if rows.len() < 2 * PER_THREAD || threads == 1 {
        return parse(&rows);
    }
    let chunk = rows.len().div_ceil(threads).max(PER_THREAD);
    std::thread::scope(|scope| {
        let parts: Vec<_> = rows.chunks(chunk).map(|part| scope.spawn(move || parse(part))).collect();
        let mut map = notion_model::RecordMap::new();
        for part in parts {
            map.absorb(part.join().expect("record parser"));
        }
        map
    })
}

/// Refreshes the client version off the UI thread and caches it.
pub fn refresh_client_version(store: StoreHandle) {
    std::thread::Builder::new()
        .name("notion-version".into())
        .spawn(move || {
            let version = notion_api::fetch_version::fetch_client_version();
            store.kv_set(
                "client_version",
                &serde_json::to_string(&version).unwrap_or_default(),
            );
        })
        .ok();
}

// ----------------------------------------------------------------------
// Onboarding views.
// ----------------------------------------------------------------------

/// The warning on the sign-in screen.
const UNOFFICIAL_NOTICE: &str = "Rotion is an unofficial app, not made by or affiliated with Notion. \
It uses Notion's internal API, which Notion's terms may not allow, so Notion could restrict or \
suspend your account. You use it at your own risk.";

/// Where the token_v2 / notion_user_id cookies live, as three terse steps.
const TOKEN_STEPS: [&str; 3] = [
    "Open app.notion.com in a browser, signed in",
    "DevTools › Application › Cookies",
    "Copy token_v2 and notion_user_id",
];

/// The website's brand tokens (website/DESIGN.md), with a light counterpart: near-black
/// or near-white page, hairline borders, three greys and a monochrome accent that inverts with
/// the theme (white on dark, near-black on light), as Notion's own primary buttons.
pub(crate) struct Brand {
    pub dark: bool,
    pub bg: Color,
    pub surface: Color,
    pub surface_2: Color,
    pub line: Color,
    pub line_strong: Color,
    pub fg: Color,
    pub fg_2: Color,
    pub fg_3: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_press: Color,
    pub on_accent: Color,
    /// A neutral light behind heroes: a faint white haze on dark, nothing on light.
    pub glow: Color,
}

impl Brand {
    pub(crate) fn new(dark: bool) -> Self {
        let c = |s: &str| rune::color::hex(s).expect("brand colour");
        if dark {
            Self {
                dark,
                bg: c("#0A0A0A"),
                surface: c("#111111"),
                surface_2: c("#191919"),
                line: c("#232323"),
                line_strong: c("#333333"),
                fg: c("#F5F5F5"),
                fg_2: c("#A3A3A3"),
                fg_3: c("#6B6B6B"),
                accent: c("#FFFFFF"),
                accent_hover: c("#E6E6E6"),
                accent_press: c("#D4D4D4"),
                on_accent: c("#0A0A0A"),
                glow: Color::WHITE.alpha(0.07),
            }
        } else {
            Self {
                dark,
                bg: c("#FAFAFA"),
                surface: c("#FFFFFF"),
                surface_2: c("#F3F3F3"),
                line: c("#E6E6E6"),
                line_strong: c("#D4D4D4"),
                fg: c("#0A0A0A"),
                fg_2: c("#525252"),
                fg_3: c("#8F8F8F"),
                accent: c("#191919"),
                accent_hover: c("#333333"),
                accent_press: c("#000000"),
                on_accent: c("#FFFFFF"),
                glow: Color::TRANSPARENT,
            }
        }
    }
}

/// System type, as on the website: SF Pro, set tight for display sizes.
pub(crate) fn brand_type(size: f32, weight: f32, line: f32, tracking_em: f32) -> rune::TextStyle {
    rune::TextStyle::new(size, weight)
        .family(rune::tok::Family::Named("System Font"))
        .lh(line)
        .tracking(size * tracking_em)
}

/// The app icon (website/public/icon.png), decoded once.
pub(crate) fn app_icon_pixels() -> &'static rune::image::Pixels {
    static ICON: std::sync::LazyLock<rune::image::Pixels> = std::sync::LazyLock::new(|| {
        let pixels = rune::image::Pixels::new();
        if let Ok(rgba) = rune::image::png_rgba8(include_bytes!("../icon/onboarding-icon.png")) {
            let (w, h) = (rgba.width(), rgba.height());
            pixels.set(w, h, rgba.into_raw());
        }
        pixels
    });
    &ICON
}

/// The faint construction grid behind the hero (the grid drawn on the app icon), fading out
/// towards the edges like the website's masked hero grid.
pub(crate) fn hero_grid(size: [f32; 2], line: Color) -> rune::Shape {
    const CELL: f32 = 56.0;
    const STEPS: usize = 4;
    const PIECE: f32 = CELL / STEPS as f32;
    let [w, h] = size;
    let center = [w * 0.5, h * 0.36];
    let reach = [w * 0.48, h * 0.62];
    let fade = |x: f32, y: f32| {
        let dx = (x - center[0]) / reach[0];
        let dy = (y - center[1]) / reach[1];
        (1.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0).powf(1.4)
    };
    let mut shape = rune::Shape::new();
    let x0 = center[0] - (center[0] / CELL).ceil() * CELL;
    let y0 = center[1] - (center[1] / CELL).ceil() * CELL;
    let mut x = x0;
    while x <= w {
        let mut y = y0;
        while y <= h {
            // One cell's left and top edge in short pieces, each tinted by its distance
            // from the focus, so the fade reads as continuous.
            for i in 0..STEPS {
                let t = i as f32 * PIECE;
                let a = fade(x, y + t + PIECE * 0.5);
                if a > 0.01 {
                    shape = shape.rect([x.round(), y + t, 1.0, PIECE], line.alpha(line.a * a));
                }
                let a = fade(x + t + PIECE * 0.5, y);
                if a > 0.01 {
                    shape = shape.rect([x + t, y.round(), PIECE, 1.0], line.alpha(line.a * a));
                }
            }
            y += CELL;
        }
        x += CELL;
    }
    shape
}

/// The onboarding screen, in the website's brand: the app icon over a faint grid and an
/// soft neutral glow, a tight two-line headline, one black-and-white primary action, an opt-in token form
/// with a three-step how-to, and the unofficial-app notice at the foot.
pub fn onboarding_view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let p = notion_ui::Pal::from_cx(cx);
    let b = Brand::new(p.dark);
    let busy = s.onboarding.busy;
    let show_token = s.onboarding.show_token;
    // Short windows get a smaller icon and headline; the token form drops the headline.
    let short = cx
        .layout_with("onboarding", |r| r[3] < 680.0)
        .unwrap_or(false);
    let compact = short || show_token;
    // A short window with the token form open drops the icon too, so Continue stays
    // above the fold (down to 720x480).
    let tight = short && show_token;
    let icon_size = if compact { 64.0 } else { 88.0 };

    let icon = rune::el()
        .key("onboarding-icon")
        .size(icon_size, icon_size)
        .pixels_fit(app_icon_pixels(), rune::SurfaceFit::Fit)
        .role("image")
        .label("Rotion");

    let display = if short {
        brand_type(30.0, 600.0, 34.0, -0.022)
    } else {
        brand_type(38.0, 600.0, 43.0, -0.022)
    };
    let headline = col()
        .center()
        .child(text("Notion, without").font(display).color(b.fg))
        .child(text("the jumping around.").font(display).color(b.fg));
    let subline = text("A native Mac app for Notion. Sign in to open your workspace.")
        .font(brand_type(15.0, 400.0, 22.0, -0.005))
        .color(b.fg_2)
        .align(rune::Align::Center)
        .wrap()
        .max_w(440.0);

    let button_label = if busy { "Opening login…" } else { "Log in with Notion" };
    let login = row()
        .key("login-button")
        .w(280.0)
        .h(44.0)
        .center()
        .gap(9.0)
        .radius(10.0)
        .fill(if busy { b.accent.mix(b.bg, 0.25) } else { b.accent })
        .hover_fill(b.accent_hover)
        .press_fill(b.accent_press)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .shadow(8.0, 24.0, if b.dark { Color::WHITE.alpha(0.10) } else { Color::BLACK.alpha(0.16) })
        .role("button")
        .label("Log in with Notion")
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 2.0, b.accent.alpha(0.45))
        .cursor(rune::Cursor::Pointer)
        .on_press_tx(move |s: &mut AppState, tx| {
            if !s.onboarding.busy {
                s.start_login();
                tx.instant();
            }
        })
        .child(icons::ic(&icons::LOG_IN, 16.0, b.on_accent))
        .child(
            text(button_label)
                .font(brand_type(15.0, 600.0, 20.0, -0.01))
                .color(b.on_accent),
        );

    let toggle_label = if show_token { "Hide token sign-in" } else { "Use a token instead" };
    let token_toggle = row()
        .key("token-toggle")
        .h(30.0)
        .px(10.0)
        .center()
        .gap(6.0)
        .radius(8.0)
        .hover_fill(b.surface_2)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .role("button")
        .label(toggle_label)
        .focusable(true)
        .press_on_return()
        .expanded(show_token)
        .focus_ring(1.0, 1.0, b.accent.alpha(0.4))
        .cursor(rune::Cursor::Pointer)
        .on_press_tx(|s: &mut AppState, tx| {
            s.onboarding.show_token = !s.onboarding.show_token;
            tx.motion(rune::Spring::new(0.22, 0.0));
        })
        .child(
            text(toggle_label)
                .font(brand_type(13.0, 500.0, 18.0, 0.0))
                .color(b.fg_2),
        )
        .child(icons::ic(
            if show_token { &icons::CHEVRON_UP } else { &icons::ARROW_RIGHT },
            13.0,
            b.fg_3,
        ));

    let caption = text(format!("v{} · Native · No telemetry", env!("CARGO_PKG_VERSION")))
        .font(rune::TextStyle::new(11.5, 400.0).family(rune::tok::Family::SystemMono).lh(16.0))
        .color(b.fg_3);

    let error = s
        .onboarding
        .error
        .clone()
        .or_else(|| s.onboarding_note.clone())
        .map(|message| {
            row()
                .key("onboarding-error")
                .w(if show_token { 324.0 } else { 360.0 })
                .h_fit()
                .px(12.0)
                .py(9.0)
                .gap(8.0)
                .radius(10.0)
                .fill(p.danger.alpha(if b.dark { 0.10 } else { 0.06 }))
                .border(1.0, p.danger.alpha(0.28))
                .role("alert")
                .child(icons::ic(&icons::CIRCLE_ALERT, 15.0, p.danger))
                .child(
                    text(message)
                        .font(brand_type(12.5, 450.0, 17.0, 0.0))
                        .color(p.danger)
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0),
                )
        });
    // With the token form open the error belongs to its fields.
    let (token_form, error) = if show_token {
        (Some(token_card(s, &b, error)), None)
    } else {
        (None, error)
    };

    // Shown before every sign-in: what Rotion is and what using it can cost.
    let notice = row()
        .key("unofficial-notice")
        .w(488.0)
        .h_fit()
        .px(14.0)
        .py(12.0)
        .gap(10.0)
        .radius(12.0)
        .fill(b.surface)
        .border(1.0, b.line)
        .role("note")
        .label(UNOFFICIAL_NOTICE)
        .child(
            col()
                .size(22.0, 22.0)
                .center()
                .radius(6.0)
                .fill(b.accent.alpha(if b.dark { 0.14 } else { 0.10 }))
                .child(icons::ic(&icons::CIRCLE_ALERT, 13.0, b.accent)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text("Unofficial app")
                        .font(brand_type(12.5, 600.0, 17.0, -0.005))
                        .color(b.fg),
                )
                .child(
                    text(UNOFFICIAL_NOTICE)
                        .font(brand_type(12.0, 400.0, 17.0, 0.0))
                        .color(b.fg_2)
                        .wrap()
                        .w_full(),
                ),
        );

    let hero = col()
        .key("onboarding-card")
        .w_full()
        .px(24.0)
        .pt(12.0)
        .pb(32.0)
        .center()
        .children((!tight).then_some(icon))
        .children((!show_token).then(|| {
            col()
                .w_full()
                .center()
                .pt(if short { 18.0 } else { 22.0 })
                .gap(if short { 10.0 } else { 14.0 })
                .child(headline)
                .child(subline)
        }))
        .children((!tight).then(|| rune::el().h(if compact { 24.0 } else { 30.0 })))
        .child(login)
        .child(rune::el().h(10.0))
        .child(token_toggle)
        .children(token_form.map(|card| col().pt(12.0).child(card)))
        .children(error.map(|e| col().pt(14.0).child(e)))
        .children((!short).then(|| col().pt(16.0).child(caption)))
        .child(rune::el().h(if compact { 24.0 } else { 36.0 }))
        .child(notice);

    let grid_line = if b.dark { Color::WHITE.alpha(0.085) } else { Color::BLACK.alpha(0.075) };
    let glow = b.glow;
    col()
        .key("onboarding")
        .w_full()
        .h_full()
        .fill(b.bg)
        .radial_gradient(
            [0.5, 0.0],
            [760.0, 460.0],
            [(0.0, glow), (0.55, glow.alpha(0.0)), (1.0, Color::TRANSPARENT)],
        )
        .shape_with(move |size, _| hero_grid(size, grid_line))
        .child(row().w_full().h(crate::titlebar::TITLEBAR_H).window_drag())
        .child(
            col()
                .key("onboarding-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(rune::ScrollSpec { stick_bottom: false })
                // Spacers instead of centring, so a tall hero (token form open, small
                // window) starts at the top and scrolls instead of clipping.
                .child(rune::el().w_full().grow(1.0))
                .child(hero)
                .child(rune::el().w_full().grow(1.0)),
        )
}

/// The token fallback: three terse steps on where the cookies are, the two fields and a
/// secondary continue button, in a hairline card.
fn token_card(s: &AppState, b: &Brand, error: Option<El>) -> El {
    let mono = rune::TextStyle::new(12.5, 400.0)
        .family(rune::tok::Family::SystemMono)
        .lh(16.0);
    let field = |edit: &rune::TextEdit, placeholder: &str| {
        rune::text_input(edit, mono)
            .single_line()
            .align_y(rune::Align::Center)
            .w_full()
            .h(36.0)
            .px(12.0)
            .color(b.fg)
            .caret(b.accent, b.accent.alpha(0.25))
            .placeholder(placeholder, b.fg_3)
            .label(placeholder)
            .radius(9.0)
            .fill(b.bg)
            .border(1.0, b.line_strong)
            .focus_border(b.accent.alpha(0.75))
            .focus_ring(3.0, 0.0, b.accent.alpha(0.18))
    };
    let token = field(&s.onboarding.token, "token_v2")
        .on_edit(|s: &mut AppState| &mut s.onboarding.token);
    let user = field(&s.onboarding.user_id, "notion_user_id")
        .on_edit(|s: &mut AppState| &mut s.onboarding.user_id);

    let steps = col().w_full().gap(7.0).children(TOKEN_STEPS.iter().enumerate().map(|(i, step)| {
        row()
            .w_full()
            .gap(10.0)
            .center_y()
            .child(
                col()
                    .size(18.0, 18.0)
                    .center()
                    .radius(9.0)
                    .fill(b.surface_2)
                    .border(1.0, b.line)
                    .child(
                        text(format!("{}", i + 1))
                            .font(brand_type(10.5, 600.0, 12.0, 0.0))
                            .color(b.fg_2),
                    ),
            )
            .child(
                text(*step)
                    .font(brand_type(12.5, 400.0, 17.0, 0.0))
                    .color(b.fg_2)
                    .grow(1.0)
                    .min_w(0.0),
            )
    }));

    let submit = row()
        .key("token-submit")
        .w_full()
        .h(36.0)
        .center()
        .radius(9.0)
        .fill(b.surface_2)
        .border(1.0, b.line_strong)
        .hover_fill(if b.dark { b.line } else { b.line.mix(b.surface_2, 0.5) })
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .role("button")
        .label("Continue with token")
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 1.0, b.accent.alpha(0.4))
        .cursor(rune::Cursor::Pointer)
        .on_press_tx(move |s: &mut AppState, tx| s.start_with_pasted_token(tx))
        .child(
            text("Continue with token")
                .font(brand_type(13.0, 600.0, 18.0, -0.005))
                .color(b.fg),
        );

    col()
        .key("token-form")
        .w(360.0)
        .padding(18.0)
        .gap(14.0)
        .radius(14.0)
        .fill(b.surface)
        .border(1.0, b.line)
        .shadow(12.0, 36.0, Color::BLACK.alpha(if b.dark { 0.35 } else { 0.06 }))
        .motion(rune::Spring::new(0.22, 0.0))
        .child(steps)
        .child(col().w_full().gap(8.0).child(token).child(user))
        .children(error)
        .child(submit)
}
/// The launch phase shows the app's empty shell (titlebar, sidebar column, page panel), so
/// the window has its final layout from the first frame.
pub fn launching_view(_s: &AppState, cx: &mut Cx<AppState>) -> El {
    let p = notion_ui::Pal::from_cx(cx);
    let gutter = notion_ui::style::SHELL_GUTTER;
    let sidebar = col().w(crate::sidebar::SIDEBAR_W).h_full();
    let panel = notion_ui::style::raised(
        col().grow(1.0).min_w(0.0).h_full().fill(p.bg).radius(notion_ui::style::PANEL_RADIUS),
        p.dark,
    );
    col()
        .key("launching")
        .w_full()
        .h_full()
        .fill(p.sidebar_bg)
        .child(row().w_full().h(crate::titlebar::TITLEBAR_H).window_drag())
        .child(
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(gutter)
                .pt(gutter)
                .pb(gutter)
                .gap(gutter)
                .child(sidebar)
                .child(panel),
        )
}
