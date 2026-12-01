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
            .name("notion-keychain".into())
            .spawn(move || {
                let event = match keychain::load_session() {
                    Ok(Some(session)) => AppEvent::LoginDone(Ok(session)),
                    Ok(None) => AppEvent::NoSession,
                    Err(err) => AppEvent::StartupFailed(format!("Keychain error: {err}")),
                };
                let _ = tx.send(event);
                waker();
            })
            .expect("keychain thread");
    }

    /// A session exists (fresh login, pasted token): save it on a worker,
    /// load the cached world, then switch to Ready.
    pub fn begin_with_session(&mut self, session: Session, tx: &mut Tx) {
        self.icons.clear();
        self.session = Some(session.clone());
        self.phase = Phase::Launching;
        self.onboarding_note = None;
        tx.instant();
        spawn_startup(session, self.events_tx.clone(), self.waker.clone());
    }

    // ------------------------------------------------------------------
    // Logout (workspace menu): wipe store + keychain, back to onboarding.
    // ------------------------------------------------------------------

    pub fn logout(&mut self, tx: &mut Tx) {
        self.phase = Phase::Onboarding;
        self.session = None;
        self.pending_writes.clear();
        self.awaiting_refresh.clear();
        self.onboarding_note = None;
        self.onboarding.busy = false;
        self.tabs = crate::tabs::Tabs::default();
        self.spaces.clear();
        self.icons.clear();
        self.sidebar_requested.clear();
        self.page_errors.clear();
        self.active_space = None;
        self.sidebar = crate::sidebar_tree::Sidebar::default();
        self.db.clear();
        self.wq.step(crate::sync::WqEvent::Logout);
        self.sync.disconnect();
        // Wipe keychain + store off the UI thread.
        if let Some(store) = self.store.take() {
            std::thread::Builder::new()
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

        // Records from cache.
        for record in &data.records {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&record.value_json) else {
                continue;
            };
            self.records.merge_response(&serde_json::json!({
                record.table_name.clone(): {
                    record.id.clone(): { "value": { "value": value }, "version": record.version }
                }
            }));
        }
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
        // Tabs.
        if let Some(json) = data.tabs_json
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
        self.open_current_page(tx);
        tx.instant();
    }

    /// Spaces are in the record map after getSpacesInitial; rebuild the
    /// workspace list and keep the active one valid.
    pub fn refresh_spaces(&mut self) {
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
                if left_space(&root.value, &space_id) {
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
        if self.active_space.is_none()
            || !self
                .spaces
                .iter()
                .any(|s| Some(&s.id) == self.active_space.as_ref())
        {
            self.active_space = self.spaces.first().map(|s| s.id.clone());
        }
        if let Some(client) = self.sync.client.clone() {
            client.set_space_id(self.active_space.clone());
        }
    }
}

fn short_space_id(id: &str) -> String {
    id.chars().take(8).collect()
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
}

/// The startup worker: everything blocking (keychain, store, records, kv)
/// off the UI thread, one message back through the event channel.
fn spawn_startup(
    session: Session,
    events: Option<crossbeam_channel::Sender<AppEvent>>,
    waker: Option<rune::Waker>,
) {
    let (Some(tx), Some(waker)) = (events, waker) else {
        return;
    };
    std::thread::Builder::new()
        .name("notion-startup".into())
        .spawn(move || {
            // Persist the session (fresh logins and re-login after expiry).
            let _ = keychain::save_session(&session);
            let store = notion_store::user_dir(&session.user_id)
                .as_deref()
                .and_then(|dir| Store::open(dir).ok());
            let Some(store) = store else {
                let _ = tx.send(AppEvent::StartupFailed(
                    "Could not open local storage".into(),
                ));
                waker();
                return;
            };
            let handle = store.handle().clone();
            let records = handle.load_all_records().unwrap_or_default();
            let tabs_json = handle.kv_get("tabs").ok().flatten();
            let db_rows_json = handle.kv_get("db_rows").ok().flatten();
            let toggles = handle.toggle_all().unwrap_or_default();
            let pending = handle.pending_queue().unwrap_or_default().into_iter()
                .filter_map(|row| serde_json::from_str(&row.tx_json).ok()).collect();
            let cached_version = handle.kv_get("client_version").ok().flatten();
            // Start from the cached version or the pinned fallback; the real
            // one is refreshed in the background once the app is ready.
            let version =
                cached_version.unwrap_or_else(|| notion_api::FALLBACK_CLIENT_VERSION.to_owned());
            let _ = tx.send(AppEvent::StartupLoaded(Box::new(StartupData {
                session,
                version,
                store,
                records,
                tabs_json,
                db_rows_json,
                toggles,
                pending,
            })));
            waker();
        })
        .expect("startup thread");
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

/// The onboarding screen: a raised card, ink primary action and an
/// opt-in token fallback for browsers that block SSO.
pub fn onboarding_view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let p = notion_ui::Pal::from_cx(cx);
    let busy = s.onboarding.busy;
    let button_label = if busy {
        "Opening login…"
    } else {
        "Log in with Notion"
    };
    let login = row()
        .key("login-button")
        .w_full()
        .h(40.0)
        .center()
        .radius(8.0)
        .fill(p.button)
        .hover(
            p.button
                .mix(if p.dark { Color::BLACK } else { Color::WHITE }, 0.08),
        )
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .role("button")
        .label("Log in with Notion")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 2.0, p.accent.alpha(0.42))
        .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
            if !s.onboarding.busy {
                s.start_login();
                tx.instant();
            }
        })
        .gap(8.0)
        .child(icons::ic(&icons::LOG_IN, 16.0, p.button_text))
        .child(
            text(button_label)
                .font(notion_ui::TextStyles::CHROME_LARGE)
                .color(p.button_text),
        );

    let toggle_label = if s.onboarding.show_token {
        "Hide token sign-in"
    } else {
        "Use a token instead"
    };
    let token_toggle = row()
        .key("token-toggle")
        .h(32.0)
        .px(8.0)
        .center()
        .gap(6.0)
        .radius(6.0)
        .hover_fill(p.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .role("button")
        .label(toggle_label)
        .focusable(true)
        .press_on_return()
        .expanded(s.onboarding.show_token)
        .focus_ring(1.0, 1.0, p.accent.alpha(0.36))
        .cursor(rune::Cursor::Pointer).on_press_tx(|s: &mut AppState, tx| {
            s.onboarding.show_token = !s.onboarding.show_token;
            tx.motion(rune::Spring::new(0.22, 0.0));
        })
        .child(icons::ic(
            if s.onboarding.show_token {
                &icons::CHEVRON_DOWN
            } else {
                &icons::CHEVRON_RIGHT
            },
            13.0,
            p.text_faint,
        ))
        .child(
            text(toggle_label)
                .font(notion_ui::TextStyles::CHROME)
                .color(p.text_muted),
        );

    let token_form = s.onboarding.show_token.then(|| {
        let token = notion_ui::widgets::input(p, &s.onboarding.token, "token_v2 cookie")
            .on_edit(|s: &mut AppState| &mut s.onboarding.token);
        let user = notion_ui::widgets::input(p, &s.onboarding.user_id, "notion_user_id cookie")
            .on_edit(|s: &mut AppState| &mut s.onboarding.user_id);
        let paste = row()
            .key("token-submit")
            .w_full()
            .h(38.0)
            .center()
            .radius(8.0)
            .border(1.0, p.border_strong)
            .hover_fill(p.hover)
            .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
            .role("button")
            .label("Continue with token")
            .focusable(true)
            .press_on_return()
            .focus_ring(1.0, 1.0, p.accent.alpha(0.36))
            .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| s.start_with_pasted_token(tx))
            .child(
                text("Continue with token")
                    .font(notion_ui::TextStyles::CHROME_MEDIUM)
                    .color(p.text),
            );
        col()
            .key("token-form")
            .w_full()
            .gap(10.0)
            .motion(rune::Spring::new(0.22, 0.0))
            .child(
                text("Paste token_v2 and notion_user_id from a signed-in browser.")
                    .font(notion_ui::TextStyles::CHROME_SMALL)
                    .color(p.text_muted)
                    .wrap()
                    .w_full(),
            )
            .child(token)
            .child(user)
            .child(paste)
    });

    let error = s
        .onboarding
        .error
        .clone()
        .or_else(|| s.onboarding_note.clone())
        .map(|message| {
            row()
                .w_full()
                .h_fit()
                .px(10.0)
                .py(8.0)
                .gap(7.0)
                .radius(8.0)
                .fill(p.danger.alpha(0.06))
                .border(1.0, p.danger.alpha(0.22))
                .child(icons::ic(&icons::CIRCLE_ALERT, 15.0, p.danger))
                .child(
                    text(message)
                        .font(notion_ui::TextStyles::CHROME_SMALL)
                        .color(p.danger)
                        .wrap()
                        .grow(1.0),
                )
        });

    col().w_full().h_full().center().fill(p.sidebar_bg).child(
        col()
            .key("onboarding-card")
            .w(420.0)
            .padding(32.0)
            .gap(18.0)
            .fill(p.surface)
            .radius(14.0)
            .border(1.0, p.border)
            .shadow(12.0, 32.0, p.shadow)
            .child(
                col()
                    .w_full()
                    .gap(10.0)
                    .center()
                    .child(
                        row()
                            .size(44.0, 44.0)
                            .center()
                            .fill(p.button)
                            .radius(12.0)
                            .child(
                                text("N")
                                    .font(notion_ui::TextStyles::CHROME_TITLE)
                                    .color(p.button_text),
                            ),
                    )
                    .child(
                        text("Notion (Rune)")
                            .font(notion_ui::TextStyles::CHROME_TITLE)
                            .color(p.text),
                    )
                    .child(
                        text("A fast, native home for your Notion workspace.")
                            .font(notion_ui::TextStyles::CHROME)
                            .color(p.text_muted),
                    ),
            )
            .child(row().h(4.0))
            .child(login)
            .child(token_toggle)
            .children(token_form)
            .children(error),
    )
}

/// The launch phase shows the app's empty shell (titlebar, sidebar, page panel) with
/// placeholder bars, so the window has its final layout from the first frame.
pub fn launching_view(_s: &AppState, cx: &mut Cx<AppState>) -> El {
    use crate::loading::skeleton;
    let p = notion_ui::Pal::from_cx(cx);
    let gutter = notion_ui::style::SHELL_GUTTER;
    let bar = p.hover;
    let mut sidebar = col()
        .w(crate::sidebar::SIDEBAR_W)
        .h_full()
        .px(8.0)
        .gap(10.0)
        .child(
            row()
                .w_full()
                .h(30.0)
                .radius(7.0)
                .fill(p.bg)
                .border(1.0, p.border),
        )
        .child(row().h(6.0))
        .child(skeleton(70.0, 10.0, bar, "launch-section"));
    for (index, width) in [150.0, 120.0, 170.0, 100.0, 140.0].into_iter().enumerate() {
        sidebar = sidebar.child(
            row()
                .h(18.0)
                .gap(8.0)
                .center_y()
                .child(skeleton(16.0, 16.0, bar, format!("launch-icon-{index}")))
                .child(skeleton(width, 10.0, bar, format!("launch-row-{index}"))),
        );
    }
    let panel = col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(p.bg)
        .radius(notion_ui::style::PANEL_RADIUS)
        .border(1.0, p.border)
        .child(row().w_full().h(48.0).px(14.0).center_y().child(skeleton(180.0, 12.0, bar, "launch-crumbs")))
        .child(
            col()
                .w_full()
                .items_center()
                .pt(80.0)
                .child(
                    col()
                        .w_full()
                        .max_w(600.0)
                        .gap(14.0)
                        .child(skeleton(260.0, 28.0, bar, "launch-title"))
                        .child(row().h(12.0))
                        .child(skeleton(520.0, 12.0, bar, "launch-line-1"))
                        .child(skeleton(470.0, 12.0, bar, "launch-line-2"))
                        .child(skeleton(500.0, 12.0, bar, "launch-line-3"))
                        .child(skeleton(350.0, 12.0, bar, "launch-line-4")),
                ),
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
