use crate::{menu_new_tab, menu_quick_find, scene, shell, state::AppState};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

fn runtime() -> Runtime<AppState> {
    let mut state = AppState::new();
    scene::install_world(&mut state);
    let mut rt = Runtime::new(state, shell::root_view, (1280.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt
}

#[test]
fn slow_version_checks_and_cached_reloads_stay_hidden() {
    let mut rt = runtime();
    rt.update(|s, tx| {
        s.sync.jobs.insert(900, crate::sync::JobKind::SyncRecords(vec!["page-home".into(), "other-page-gap".into()]));
        s.sync.jobs.insert(901, crate::sync::JobKind::LoadPage("page-home".into()));
        crate::sync_progress::poll(s, 0.0, tx);
        crate::sync_progress::poll(s, 2.0, tx);
    });
    rt.frame(2.0);
    assert!(rt.find("sync-progress-sweep").is_none());
}

#[test]
fn server_refresh_bar_is_delayed_and_does_not_move_the_page() {
    let mut rt = runtime();
    let before = rt.find("page-header").unwrap();
    let intro = rt.state.records.get("block", "b-intro").unwrap().clone();
    rt.update(|s, tx| {
        s.sync.jobs.insert(901, crate::sync::JobKind::LoadPage("page-home".into()));
        crate::sync_progress::poll(s, 0.0, tx);
        s.records.remove("block", "b-intro");
        s.sync.jobs.insert(900, crate::sync::JobKind::SyncRecords(vec!["page-home".into(), "b-intro".into()]));
        crate::sync_progress::poll(s, 0.0, tx);
    });
    rt.frame(0.0);
    assert!(rt.find("sync-progress-sweep").is_none());
    rt.update(|s, tx| { crate::sync_progress::poll(s, 0.5, tx); });
    rt.frame(0.5);
    assert!(rt.find("sync-progress-sweep").is_some());
    assert_eq!(rt.find("page-header").unwrap(), before);
    rt.update(move |s, tx| {
        // The cached reload is still running, but its last gap has been filled.
        s.records.insert(notion_model::Pointer::block("b-intro", "space-1"), intro);
        s.sync.take_kind(900);
        crate::sync_progress::poll(s, 1.0, tx);
    });
    rt.frame(1.0);
    assert!(rt.find("sync-progress-sweep").is_some(), "kept during fade-out");
    rt.update(|s, tx| { crate::sync_progress::poll(s, 1.3, tx); });
    rt.frame(1.3);
    assert!(rt.find("sync-progress-sweep").is_none());
}

#[test]
fn pending_writes_alone_do_not_show_the_server_refresh_bar() {
    let mut rt = runtime();
    rt.update(|s, tx| {
        s.wq.pending = 2;
        crate::sync_progress::poll(s, 0.0, tx);
        crate::sync_progress::poll(s, 1.0, tx);
    });
    rt.frame(1.0);
    assert!(rt.find("sync-progress-sweep").is_none());
}

#[test]
fn quick_find_focuses_input_and_lists_recent_pages() {
    let mut rt = runtime();
    rt.update(menu_quick_find);
    rt.frame(0.1);
    assert_eq!(rt.presented_focus_key(), Some("quick-find-input"));
    assert!(!rt.state.quick_find.hits.is_empty());
    rt.key(KeyEvent { key: Key::Text("no".into()), mods: Mods::default() });
    rt.frame(0.1);
    assert_eq!(rt.state.quick_find.query.text, "no");
    assert!(rt.state.quick_find.hits.iter().any(|hit| hit.title == "Notes"));
}

#[test]
fn new_tab_opens_search_first_and_the_chosen_page_in_a_new_tab() {
    let mut rt = runtime();
    let before = rt.state.tabs.tabs.len();
    rt.update(menu_new_tab);
    rt.frame(0.1);
    assert!(rt.state.quick_find.open);
    assert_eq!(rt.state.tabs.tabs.len(), before, "no tab until a page is chosen");
    rt.key(KeyEvent { key: Key::Text("notes".into()), mods: Mods::default() });
    rt.frame(0.1);
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    rt.frame(0.1);
    assert_eq!(rt.state.tabs.tabs.len(), before + 1, "the chosen page opens in a new tab");
    assert!(!rt.state.quick_find.open);
    assert!(rt.state.tabs.active_tab().unwrap().current().is_some());
}

#[test]
fn root_paste_reaches_focused_page_editor() {
    let mut state = AppState::new();
    scene::install_world(&mut state);
    let mut crdt = notion_model::CrdtText::empty();
    crdt.insert_text(&notion_model::ClientId::new(), 0, "Hello").unwrap();
    let record = notion_model::Record::new(serde_json::json!({
        "id": "b-intro", "type": "text", "alive": true, "version": 100,
        "space_id": "space-1", "parent_id": "page-home", "parent_table": "block",
        "properties": { "title": [["Hello"]] },
        "crdt_data": crdt.to_data(), "crdt_format_version": 1
    }), None);
    state.records.insert(notion_model::Pointer::block("b-intro", "space-1"), record);
    let mut rt = Runtime::new(state, shell::root_view, (1280.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let (x, y) = rt.find("text-b-intro").expect("visible editor block");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    rt.paste(" pasted");
    rt.frame(0.1);
    let text = rt.state.records.block("b-intro").unwrap().crdt().unwrap().visible_text();
    assert!(text.contains(" pasted"), "{text}");
}

#[test]
fn database_row_breadcrumb_follows_collection_and_database_ancestors() {
    let mut s = AppState::new();
    scene::install_world(&mut s);
    s.records.apply_operations(&[
        notion_model::Operation::update(notion_model::Pointer::new("block","page-db",None),serde_json::json!({"parent_id":"page-projects","parent_table":"block"})),
        notion_model::Operation::update(notion_model::Pointer::new("block","row-1",None),serde_json::json!({"properties":{"title":[[""]]}})),
    ]).unwrap();
    let chain = shell::breadcrumb_chain(&s,"row-1");
    assert_eq!(chain, vec![("page-projects".into(),"Projects".into()),("page-db".into(),"Tasks".into()),("row-1".into(),"New page".into())]);
}

#[test]
fn switching_tabs_keeps_each_tabs_scroll_position() {
    let mut state = AppState::new();
    scene::install_world(&mut state);
    let mut ids = Vec::new();
    for i in 0..80 {
        let id = format!("b-long-{i}");
        let text = format!("Line {i}");
        let mut crdt = notion_model::CrdtText::empty();
        crdt.insert_text(&notion_model::ClientId::new(), 0, &text).unwrap();
        state.records.insert(notion_model::Pointer::block(id.clone(), "space-1"), notion_model::Record::new(serde_json::json!({
            "id": id, "type": "text", "alive": true, "version": 1,
            "space_id": "space-1", "parent_id": "page-home", "parent_table": "block",
            "properties": { "title": [[text]] },
            "crdt_data": crdt.to_data(), "crdt_format_version": 1
        }), None));
        ids.push(id);
    }
    let mut page = state.records.get("block", "page-home").unwrap().clone();
    page.value["content"] = serde_json::json!(ids);
    state.records.insert(notion_model::Pointer::block("page-home", "space-1"), page);
    let mut rt = Runtime::new(state, shell::root_view, (1280.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.find("text-b-long-3").expect("visible block");
    rt.update(|_, tx| tx.scroll_to_y("editor-scroll-page-home", 900.0));
    for i in 0..30 {
        rt.frame(0.5 + 0.02 * i as f64);
    }
    let before = rt.state.tabs.tabs[0].editor.scroll_y();
    assert!(before > 100.0, "scrolled: {before}");
    let mut t = 2.0;
    let top_of = |rt: &Runtime<AppState>| rt.find("text-b-long-0").map(|(_, y)| y);
    for index in [1, 0] {
        let (tx, ty) = rt.find(&crate::titlebar::tab_key(rt.state.tabs.tabs[index].id)).unwrap();
        rt.pointer_down(tx, ty);
        rt.pointer_up(tx, ty);
        rt.frame(t);
        t += 0.02;
        if index == 0 {
            // The very first frame is already at the old height, not at the top.
            assert!(top_of(&rt).is_none_or(|y| y < 0.0), "first frame at the top: {:?}", top_of(&rt));
        }
        for _ in 0..20 {
            rt.frame(t);
            t += 0.02;
        }
    }
    assert_eq!(rt.state.tabs.active, 0);
    let after = rt.state.tabs.tabs[0].editor.scroll_y();
    assert!((after - before).abs() < 1.0, "before {before}, after {after}");
    // Navigating away and back in the same tab lands at the same height again.
    rt.update(|s, tx| s.open_location(crate::tabs::Location::Page("page-notes".into()), false, tx));
    for _ in 0..20 {
        rt.frame(t);
        t += 0.02;
    }
    rt.update(|s, tx| {
        s.go_history(false, tx);
    });
    for _ in 0..20 {
        rt.frame(t);
        t += 0.02;
    }
    let back = rt.state.tabs.tabs[0].editor.scroll_y();
    assert!((back - before).abs() < 1.0, "before {before}, after back {back}");
}

#[test]
fn cache_rebuild_replaces_older_local_records_and_walks_subpages() {
    let mut rt = runtime();
    let local = rt.state.records.get("block", "page-home").unwrap().clone();
    let mut remote = local.value.clone();
    remote["version"] = serde_json::json!(1);
    remote["properties"]["title"] = serde_json::json!([["Home from server"]]);
    remote["content"] = serde_json::json!(["sub-a"]);
    let response = serde_json::json!({"recordMap": {"block": {
        "page-home": {"value": {"value": remote, "role": "editor"}},
        "sub-a": {"value": {"value": {"id": "sub-a", "type": "page", "alive": true, "version": 3,
            "parent_id": "page-home", "parent_table": "block", "space_id": "space-1",
            "properties": {"title": [["Sub"]]}}, "role": "editor"}}
    }}});
    rt.update(|s, tx| {
        let mut rebuild = crate::state::Rebuild { root: "page-home".into(), pending: 1, ..Default::default() };
        rebuild.seen.insert("page-home".into());
        s.rebuild = Some(rebuild);
        s.rebuild_page_done("page-home", Some(&response), tx);
    });
    // Replaced although the server version is lower than the local one.
    assert_eq!(rt.state.records.block("page-home").unwrap().title(), "Home from server");
    // The subpage is queued next (no client in tests, so it cannot be submitted).
    let rebuild = rt.state.rebuild.as_ref();
    assert!(rebuild.is_none_or(|r| r.seen.contains("sub-a")), "{rebuild:?}");
    assert!(local.version > 1);
}

/// App start: the restored tab's page is drawn at its saved height on its first frame,
/// not at the top and then jumping down (finish_startup restores the scroll in the same tx).
#[test]
fn startup_draws_restored_page_at_saved_scroll() {
    let mut state = AppState::new();
    scene::install_world(&mut state);
    let mut ids = Vec::new();
    for i in 0..80 {
        let id = format!("b-long-{i}");
        let text = format!("Line {i}");
        let mut crdt = notion_model::CrdtText::empty();
        crdt.insert_text(&notion_model::ClientId::new(), 0, &text).unwrap();
        state.records.insert(notion_model::Pointer::block(id.clone(), "space-1"), notion_model::Record::new(serde_json::json!({
            "id": id, "type": "text", "alive": true, "version": 1,
            "space_id": "space-1", "parent_id": "page-home", "parent_table": "block",
            "properties": { "title": [[text]] },
            "crdt_data": crdt.to_data(), "crdt_format_version": 1
        }), None));
        ids.push(id);
    }
    let mut page = state.records.get("block", "page-home").unwrap().clone();
    page.value["content"] = serde_json::json!(ids);
    state.records.insert(notion_model::Pointer::block("page-home", "space-1"), page);
    state.tabs.tabs[0].editor.set_scroll_y(900.0);
    state.phase = crate::state::Phase::Launching;
    let mut rt = Runtime::new(state, shell::root_view, (1280.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(|s, tx| {
        s.phase = crate::state::Phase::Ready;
        s.restore_active_scroll(tx);
        tx.instant();
    });
    rt.frame(0.02);
    let top = rt.find("text-b-long-0").map(|(_, y)| y);
    assert!(top.is_none_or(|y| y < 0.0), "first frame at the top: {top:?}");
}

/// Cmd-N: a page whose creation is still unsent is not loaded from Notion (it does not
/// exist there yet, so loadPageChunk answered 400 and a "Could not load page" toast showed).
#[test]
fn new_page_is_not_loaded_before_its_creation_is_sent() {
    let mut state = AppState::new();
    scene::install_world(&mut state);
    let mut rt = Runtime::new(state, shell::root_view, (1280.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let parent = rt.state.current_page().unwrap().to_owned();
    let mut created = None;
    rt.update(|s, tx| created = s.create_subpage(&parent, tx));
    let new_id = created.expect("page created");
    // Locally the fresh page has no content yet, which on its own means "load it".
    assert!(rt.state.page_needs_load(&new_id));
    // While its creation waits in the write queue, it is not loaded.
    rt.state.track_pending(&serde_json::json!({
        "id": "tx-new-page",
        "operations": [{ "pointer": { "table": "block", "id": new_id } }]
    }));
    assert!(!rt.state.page_needs_load(&new_id));
    // Once Notion acknowledged it, loading is allowed again.
    rt.state.pending_writes.clear();
    assert!(rt.state.page_needs_load(&new_id));
}

#[test]
fn favorite_star_and_page_menu_toggle_the_sidebar_favorites() {
    let mut rt = runtime();
    let page = rt.state.current_page().expect("shell scene opens a page").to_owned();
    let favorites = |rt: &Runtime<AppState>| -> Vec<String> {
        let s = &rt.state;
        let view = s.records.space_view(s.active_space_view_id().unwrap());
        crate::sidebar_tree::section_rows(&s.records, crate::sidebar_tree::SectionKind::Favorites, view.as_ref(), &s.sidebar)
            .into_iter().map(|row| row.page_id).collect()
    };
    let before = favorites(&rt);
    assert!(!before.contains(&page));
    assert!(rt.find("page-open-in-notion").is_some(), "Open in Notion sits in the header");

    // Star: prepended at once (optimistic), so the sidebar's Favorites lead with it.
    let (x, y) = rt.find("page-favorite").expect("star in the page header");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert_eq!(favorites(&rt)[0], page);
    assert!(rt.state.is_favorite(&page));

    // ··· menu: "Remove from Favorites" restores the original list.
    let (x, y) = rt.find("page-more").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    let (x, y) = rt.find("menu-favorite").expect("favorite item in the page menu");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert_eq!(favorites(&rt), before);
    assert!(rt.state.row_menu.is_none());
}

#[test]
fn open_in_notion_uses_the_app_notion_com_page_url() {
    assert_eq!(
        crate::writes::notion_url("12345678-90ab-cdef-1234-567890abcdef"),
        "https://app.notion.com/p/1234567890abcdef1234567890abcdef"
    );
}
#[test]
fn tabs_pin_from_the_context_menu_and_reorder_by_dragging() {
    let mut rt = runtime();
    rt.update(|s, tx| {
        s.tabs = crate::tabs::Tabs::default();
        for page in ["page-db", "page-notes", "page-home"] {
            s.open_location(crate::tabs::Location::Page(page.into()), true, tx);
        }
    });
    let mut t = 0.1;
    fn settle(rt: &mut Runtime<AppState>, t: &mut f64) {
        for _ in 0..10 {
            rt.frame(*t);
            *t += 0.02;
        }
    }
    settle(&mut rt, &mut t);
    let ids = |rt: &Runtime<AppState>| -> Vec<String> {
        rt.state.tabs.tabs.iter().map(|tab| tab.current().unwrap().location.page_id().to_owned()).collect()
    };
    let before = ids(&rt);
    assert_eq!(before.len(), 3);
    let active = before[rt.state.tabs.active].clone();

    // Right-click the last tab, "Pin tab": it moves first and shrinks to its icon.
    let (x, y) = rt.find(&format!("tab-{}", rt.state.tabs.tabs[2].id)).unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    settle(&mut rt, &mut t);
    assert_eq!(rt.state.tab_menu, Some(2));
    let (mx, my) = rt.find("menu-pin-tab").expect("pin item");
    rt.pointer_down(mx, my);
    rt.pointer_up(mx, my);
    settle(&mut rt, &mut t);
    assert!(rt.state.tab_menu.is_none());
    assert_eq!(ids(&rt), [before[2].clone(), before[0].clone(), before[1].clone()]);
    assert!(rt.state.tabs.tabs[0].pinned);
    let (pinned_rect, _) = rt.presented(&format!("tab-{}", rt.state.tabs.tabs[0].id)).unwrap();
    let (normal_rect, _) = rt.presented(&format!("tab-{}", rt.state.tabs.tabs[1].id)).unwrap();
    assert!(pinned_rect[2] < 40.0 && normal_rect[2] > 100.0, "{pinned_rect:?} {normal_rect:?}");
    assert!(rt.find(&format!("tab-close-{}", rt.state.tabs.tabs[0].id)).is_none(), "pinned tabs show only the icon");
    assert_eq!(ids(&rt)[rt.state.tabs.active], active);

    // Drag the second tab past the third.
    let (x, y) = rt.find(&format!("tab-{}", rt.state.tabs.tabs[1].id)).unwrap();
    let (x2, _) = rt.find(&format!("tab-{}", rt.state.tabs.tabs[2].id)).unwrap();
    rt.pointer_down(x, y);
    for step in 1..=10 {
        rt.pointer_move(x + (x2 + 40.0 - x) * step as f32 / 10.0, y);
        rt.frame(t);
        t += 0.02;
    }
    rt.pointer_up(x2 + 40.0, y);
    settle(&mut rt, &mut t);
    assert!(rt.state.tab_drag.is_none());
    assert_eq!(ids(&rt), [before[2].clone(), before[1].clone(), before[0].clone()]);
    // As in Chrome, pressing a tab to drag it selects it.
    assert_eq!(ids(&rt)[rt.state.tabs.active], before[0], "the dragged tab is selected");

    // An unpinned tab can't be dragged in front of a pinned one.
    let (x, y) = rt.find(&format!("tab-{}", rt.state.tabs.tabs[2].id)).unwrap();
    let (x0, _) = rt.find(&format!("tab-{}", rt.state.tabs.tabs[0].id)).unwrap();
    rt.pointer_down(x, y);
    for step in 1..=10 {
        rt.pointer_move(x + (x0 - 10.0 - x) * step as f32 / 10.0, y);
        rt.frame(t);
        t += 0.02;
    }
    rt.pointer_up(x0 - 10.0, y);
    settle(&mut rt, &mut t);
    assert_eq!(ids(&rt), [before[2].clone(), before[0].clone(), before[1].clone()]);
    assert!(rt.state.tabs.tabs[0].pinned);
}

/// Notion's "Load more": a query with hasMore shows the row; pressing it asks for one
/// more page with the view's compiled request, and later refreshes keep that limit.
#[test]
fn database_load_more_asks_for_the_next_page() {
    let mut rt = runtime();
    let install = scene::scenes().iter().find(|(name, _)| *name == "db-more").unwrap().1;
    rt.update(|s, _| install(s));
    rt.update(|s, _| {
        if let Some(state) = s.db.get_mut("page-db") { state.has_more = false; state.compiled = None; state.page_size = 0; }
    });
    let view = crate::db::view_ids(&rt.state.records, "page-db")[0].clone();
    let response = |rows: &[&str], more: bool, limit: u32| serde_json::json!({
        "result": {"type": "reducer", "reducerResults": {"collection_group_results": {"type": "results", "blockIds": rows, "hasMore": more}}},
        "compiledRequest": {"collectionView": {"id": view.clone()}, "loader": {"sort": [], "reducers": {"collection_group_results": {"type": "results", "limit": limit}}}},
        "recordMap": {}
    });
    let first = response(&["row-1", "row-2"], true, 2);
    let kind = crate::sync::JobKind::QueryDb { block_id: "page-db".into(), view_id: view.clone() };
    rt.update(|s, tx| { s.apply_job(kind.clone(), Ok(first.clone()), tx); });
    rt.frame(0.1);
    let state = rt.state.db["page-db"].clone();
    assert!(state.has_more);
    assert_eq!(state.page_size, 2);
    assert_eq!(state.next_limit(), 4);
    let (x, y) = rt.find("db-load-more").expect("Load more row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.2);
    // No client in tests: the query is not sent, but the state asks for the next page.
    let state = rt.state.db["page-db"].clone();
    assert_eq!(state.limit, 4);
    assert!(state.loading_more);
    // The bigger answer replaces the rows; without hasMore the row goes away.
    let all = response(&["row-1", "row-2", "row-3"], false, 4);
    rt.update(|s, tx| { s.apply_job(kind.clone(), Ok(all.clone()), tx); });
    rt.frame(0.3);
    let state = rt.state.db["page-db"].clone();
    assert_eq!(state.rows, vec!["row-1", "row-2", "row-3"]);
    assert!(!state.loading_more && !state.has_more);
    assert_eq!(state.page_size, 2, "a Load more answer does not change the step");
    assert!(rt.find("db-load-more").is_none());
    // An answer for a view the user already left is ignored.
    let stale = crate::sync::JobKind::QueryDb { block_id: "page-db".into(), view_id: "other-view".into() };
    rt.update(|s, tx| { s.apply_job(stale, Ok(response(&["row-9"], true, 2)), tx); });
    assert_eq!(rt.state.db["page-db"].rows.len(), 3);
}

#[test]
fn joined_teams_restore_missing_sidebar_and_replace_unavailable_private_start_page() {
    use crate::sidebar_tree::{SectionKind, section_rows};
    use crate::sync::JobKind;
    use serde_json::json;

    let response = json!({
        "teams": [{"id":"web","type":"Joined"}, {"id":"other","type":"Unjoined"}],
        "recordMap": {"team": {"web": {"value": {"role":"editor","value":{
            "id":"web","space_id":"space-1","version":1,"name":"Website","team_pages":["info","content"]
        }}}}}
    });
    for teams_first in [false, true] {
        let mut rt = runtime();
        rt.update(|s, tx| {
            s.merge_records(&json!({"space_view":{"sv-1":{"value":{
                "id":"sv-1","space_id":"space-1","version":9,"private_pages":["gone"]
            }}}}));
            s.tabs = crate::tabs::Tabs::default();
            s.tabs.open(crate::tabs::Location::Page("gone".into()));
            let teams = JobKind::JoinedTeams("space-1".into());
            if teams_first {
                s.apply_job(teams.clone(), Ok(response.clone()), tx);
            }
            s.apply_job(JobKind::SidebarRecords(vec![("block".into(), "gone".into())]),
                Ok(json!({"block":{"gone":{"value":{"role":"editor"}}}})), tx);
            if !teams_first {
                s.apply_job(teams, Ok(response.clone()), tx);
            }
            assert_eq!(s.current_page(), Some("info"));
            assert_eq!(s.tabs.active_tab().unwrap().entries.len(), 1);
            assert_eq!(s.space_view_pages(), ["info", "content"]);
            let view = s.records.space_view("sv-1").unwrap();
            let rows = section_rows(&s.records, SectionKind::Teamspaces, Some(&view), &s.sidebar);
            assert_eq!(rows[0].title, "Website");
            assert_eq!(rows.iter().map(|row| row.page_id.as_str()).collect::<Vec<_>>(), ["web", "info", "content"]);
            assert!(s.sidebar_requested.contains("space-1:block:content"));
        });
    }
}

#[test]
fn late_team_discovery_does_not_change_another_workspace_or_override_view_order() {
    let mut rt = runtime();
    let before = rt.state.space_view_pages();
    rt.update(|s, tx| {
        for space in ["space-2", "space-1"] {
            s.apply_job(crate::sync::JobKind::JoinedTeams(space.into()),
                Ok(serde_json::json!({"teams":[{"id":"extra","type":"Joined"}]})), tx);
            let view = s.records.space_view("sv-1").unwrap();
            assert_eq!(s.sidebar.teams(view).collect::<Vec<_>>(), ["team-1"]);
            assert_eq!(s.space_view_pages(), before);
        }
    });
}

/// Each workspace keeps its own tab strip: switching stores the current one (pages, history,
/// pins) and brings back the other's, so no page of one workspace stays open in another,
/// also when the strips come back from the store after a relaunch.
#[test]
fn switching_workspaces_swaps_their_tab_strips() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = runtime();
    rt.update(|s, tx| {
        s.store = Some(notion_store::Store::open(dir.path()).unwrap());
        s.spaces.push(crate::state::SpaceInfo {
            id: "space-2".into(),
            name: "Other".into(),
            icon: None,
            space_view_id: None,
        });
        s.tabs = crate::tabs::Tabs::default();
        s.tabs_space = Some("space-1".into());
        for page in ["page-home", "page-notes"] {
            s.open_location(crate::tabs::Location::Page(page.into()), true, tx);
        }
        s.tabs.set_pinned(1, true);
        s.tabs.activate(1);
    });
    fn ids_of(tabs: &crate::tabs::Tabs) -> Vec<Option<String>> {
        tabs.tabs.iter().map(|tab| tab.current().map(|e| e.location.page_id().to_owned())).collect()
    }
    let ids = |s: &AppState| ids_of(&s.tabs);
    assert_eq!(ids(&rt.state), [Some("page-notes".into()), Some("page-home".into())]);

    rt.update(|s, tx| crate::flows::switch_space(s, "space-2", tx));
    assert_eq!(ids(&rt.state), [None], "a workspace without tabs starts with one empty tab");
    assert_eq!(rt.state.tabs_space.as_deref(), Some("space-2"));
    rt.update(|s, tx| s.open_location(crate::tabs::Location::Page("page-db".into()), false, tx));

    rt.update(|s, tx| crate::flows::switch_space(s, "space-1", tx));
    assert_eq!(ids(&rt.state), [Some("page-notes".into()), Some("page-home".into())]);
    assert!(rt.state.tabs.tabs[0].pinned && !rt.state.tabs.tabs[1].pinned);
    assert_eq!(rt.state.tabs.active, 1, "the active tab comes back too");

    // Every strip is stored in one value, which the next launch reads on its worker.
    let store = rt.state.store.as_ref().unwrap().handle().clone();
    store.flush().unwrap();
    let json = store.kv_get(crate::state::TABS_BY_SPACE).unwrap().unwrap();
    let all: std::collections::BTreeMap<String, crate::tabs::TabsSnapshot> = serde_json::from_str(&json).unwrap();
    assert_eq!(all.keys().collect::<Vec<_>>(), ["space-1", "space-2"]);
    assert_eq!(all["space-1"].pinned, [true, false]);
    let other = crate::tabs::Tabs::restore(serde_json::from_str(&serde_json::to_string(&all["space-2"]).unwrap()).unwrap());
    assert_eq!(ids_of(&other), [Some("page-db".into())]);
}

#[test]
fn find_on_page_counts_matches_opens_closed_toggles_and_escape_selects_the_match() {
    let mut state = AppState::new();
    crate::showcase_scene::toggle_closed(&mut state);
    let mut rt = Runtime::new(state, shell::root_view, (1280.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(crate::page_find::open);
    rt.frame(0.1);
    assert_eq!(rt.presented_focus_key(), Some("page-find-input"));
    rt.key(KeyEvent { key: Key::Text("THE".into()), mods: Mods::default() });
    rt.frame(0.1);
    let status = |rt: &Runtime<AppState>| rt.state.tabs.active_tab().unwrap().editor.find_status(&rt.state.records);
    assert_eq!(status(&rt).total, 6, "case-insensitive, closed toggle included");
    assert_eq!(status(&rt).current, Some(0));
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    rt.frame(0.1);
    assert_eq!(status(&rt).current, Some(1));
    rt.key(KeyEvent { key: Key::Enter, mods: Mods { shift: true, ..Mods::default() } });
    rt.key(KeyEvent { key: Key::Enter, mods: Mods { shift: true, ..Mods::default() } });
    rt.frame(0.1);
    assert_eq!(status(&rt).current, Some(5), "wraps backwards");

    rt.update(|s, tx| {
        s.page_find.query.replace_text("release");
        crate::page_find::search(s, tx);
    });
    rt.frame(0.1);
    assert_eq!(status(&rt).total, 1);
    assert!(rt.state.toggles_open.contains("b-q1"), "the toggle hiding the match opened");

    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(0.1);
    assert!(rt.state.page_find.page.is_none());
    assert!(!rt.state.tabs.active_tab().unwrap().editor.find_active());
    assert_eq!(
        rt.state.tabs.active_tab().unwrap().editor.selected_text(&rt.state.records).as_deref(),
        Some("release"),
        "the match stays selected",
    );
}

#[test]
fn middle_click_closes_a_tab_and_opens_pages_in_the_background() {
    let mut rt = runtime();
    rt.update(|s, tx| {
        s.tabs = crate::tabs::Tabs::default();
        for page in ["page-home", "page-db"] {
            s.open_location(crate::tabs::Location::Page(page.into()), true, tx);
        }
    });
    let mut t = 0.1;
    let mut settle = |rt: &mut Runtime<AppState>| {
        for _ in 0..10 {
            rt.frame(t);
            t += 0.02;
        }
    };
    settle(&mut rt);
    let ids = |s: &AppState| -> Vec<String> {
        s.tabs.tabs.iter().map(|tab| tab.current().unwrap().location.page_id().to_owned()).collect()
    };

    // OpenCode's close slot: centred top to bottom, 4 pt in from the tab's right edge.
    let (tab_rect, _) = rt.presented(&format!("tab-{}", rt.state.tabs.tabs[1].id)).unwrap();
    let (close_rect, _) = rt.presented(&format!("tab-close-{}", rt.state.tabs.tabs[1].id)).unwrap();
    let top = close_rect[1] - tab_rect[1];
    let bottom = tab_rect[1] + tab_rect[3] - close_rect[1] - close_rect[3];
    let right = tab_rect[0] + tab_rect[2] - close_rect[0] - close_rect[2];
    assert!((top - bottom).abs() < 0.5 && (right - 4.0).abs() < 0.5, "top {top} bottom {bottom} right {right}");

    // A middle click on the sidebar's Notes row adds a tab but keeps the current page.
    let (x, y) = rt.find("sb-Private-page-page-notes").expect("Notes row in the sidebar");
    rt.button_down(x, y, rune::PointerButton::Middle);
    rt.button_up(x, y, rune::PointerButton::Middle);
    settle(&mut rt);
    assert_eq!(ids(&rt.state), ["page-home", "page-db", "page-notes"]);
    assert_eq!(rt.state.tabs.active, 1, "the current tab stays selected");

    // A middle click on an inactive tab closes it.
    let (x, y) = rt.find(&format!("tab-{}", rt.state.tabs.tabs[0].id)).unwrap();
    rt.button_down(x, y, rune::PointerButton::Middle);
    rt.button_up(x, y, rune::PointerButton::Middle);
    settle(&mut rt);
    assert_eq!(ids(&rt.state), ["page-db", "page-notes"]);
    assert_eq!(rt.state.tabs.active, 0);
}

#[test]
fn database_row_breadcrumb_uses_embedding_page_in_all_tab_modes() {
    use crate::tabs::Location;
    for mode in 0..3 {
        let mut rt = runtime();
        crate::flows::set_tab_location(&mut rt.state, Location::Page("page-home".into()));
        rt.update(move |s, tx| {
            if mode == 2 {
                s.open_location_background(Location::Page("row-1".into()), tx);
            } else {
                s.open_location(Location::Page("row-1".into()), mode == 1, tx);
            }
        });
        if mode == 2 { rt.state.tabs.active = rt.state.tabs.tabs.len() - 1; }
        let entry = rt.state.tabs.active_tab().unwrap().current().unwrap();
        assert_eq!(entry.database_origin.as_deref(), Some("page-home"));
        let chain = shell::breadcrumb_chain(&rt.state, "row-1");
        assert_eq!(chain[0], ("page-home".into(), "Home".into()));
        assert_eq!(
            chain.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
            ["page-home", "b-inline-db", "row-1"]
        );
        assert_eq!(crate::titlebar::page_icon(&rt.state, &Location::Page(chain[0].0.clone())).as_deref(), Some("🏠"));

        // The origin survives persistence and back/forward navigation.
        let json = serde_json::to_string(entry).unwrap();
        let restored: crate::tabs::Entry = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.database_origin.as_deref(), Some("page-home"));
        let tab = rt.state.tabs.active_tab_mut().unwrap();
        tab.navigate(Location::Page("page-notes".into()));
        tab.go(false);
        assert_eq!(shell::breadcrumb_chain(&rt.state, "row-1"), chain);
    }
}

#[test]
fn database_row_breadcrumb_uses_actual_linked_view_origin() {
    use crate::tabs::Location;
    let mut rt = runtime();
    rt.state.records.apply_operations(&[
        notion_model::Operation::update(notion_model::Pointer::new("block", "page-projects", None), serde_json::json!({"content":["b-inline-db"]})),
    ]).unwrap();
    crate::flows::set_tab_location(&mut rt.state, Location::Page("page-projects".into()));
    rt.update(|s, tx| s.open_location(Location::Page("row-1".into()), false, tx));
    assert_eq!(shell::breadcrumb_chain(&rt.state, "row-1")[0], ("page-projects".into(), "Projects".into()));
}

#[test]
fn database_row_breadcrumb_does_not_use_unrelated_current_page() {
    use crate::tabs::Location;
    let mut rt = runtime();
    crate::flows::set_tab_location(&mut rt.state, Location::Page("page-notes".into()));
    rt.update(|s, tx| s.open_location(Location::Page("row-1".into()), false, tx));
    assert!(rt.state.tabs.active_tab().unwrap().current().unwrap().database_origin.is_none());
    assert_eq!(shell::breadcrumb_chain(&rt.state, "row-1")[0], ("page-db".into(), "Tasks".into()));
    let legacy: crate::tabs::Entry = serde_json::from_value(serde_json::json!({"location":{"Page":"row-1"},"scroll_y":0})).unwrap();
    assert!(legacy.database_origin.is_none());
}

#[test]
fn database_row_breadcrumb_includes_owned_inline_database_and_skips_layout() {
    let mut s = AppState::new();
    scene::install_world(&mut s);
    s.records.apply_operations(&[
        notion_model::Operation::update(notion_model::Pointer::new("collection", "col-1", None), serde_json::json!({"parent_id":"b-inline-db","parent_table":"block"})),
        notion_model::Operation::update(notion_model::Pointer::new("block", "b-inline-db", None), serde_json::json!({"parent_id":"b-toggle","parent_table":"block"})),
        notion_model::Operation::update(notion_model::Pointer::new("block", "b-toggle", None), serde_json::json!({"parent_id":"page-home","parent_table":"block"})),
    ]).unwrap();
    let chain = shell::breadcrumb_chain(&s, "row-1");
    assert_eq!(chain[0], ("page-home".into(), "Home".into()));
    assert_eq!(chain.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["page-home", "b-inline-db", "row-1"]);
    assert_eq!(chain[1].1, "Tasks");
}

#[test]
fn database_row_breadcrumb_keeps_embedding_context_on_nested_pages() {
    use crate::tabs::Location;
    for mode in 0..3 {
        let mut rt = runtime();
        rt.state.records.apply_operations(&[
            notion_model::Operation::update(notion_model::Pointer::new("block", "b-child", None), serde_json::json!({"parent_id":"row-1","parent_table":"block"})),
        ]).unwrap();
        crate::flows::set_tab_location(&mut rt.state, Location::Page("page-home".into()));
        rt.update(|s, tx| s.open_location(Location::Page("row-1".into()), false, tx));
        rt.update(move |s, tx| {
            if mode == 2 {
                s.open_location_background(Location::Page("b-child".into()), tx);
            } else {
                s.open_location(Location::Page("b-child".into()), mode == 1, tx);
            }
        });
        if mode == 2 { rt.state.tabs.active = rt.state.tabs.tabs.len() - 1; }
        let entry = rt.state.tabs.active_tab().unwrap().current().unwrap();
        assert_eq!(entry.database_origin.as_deref(), Some("page-home"));
        let chain = shell::breadcrumb_chain(&rt.state, "b-child");
        assert_eq!(chain.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["page-home", "b-inline-db", "row-1", "b-child"]);
        assert_eq!(chain[0].1, "Home");
        let (x, y) = {
            rt.frame(0.1);
            rt.find("crumb-page-home").expect("embedding page crumb")
        };
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.2);
        assert_eq!(rt.state.active_location(), Some(Location::Page("page-home".into())), "tab mode {mode}");
    }
}

/// Issue #4: a pasted file creates its block and uploads into it; Notion only signs the
/// upload once it saved that block, so the upload waits for the acknowledgement.
#[test]
fn uploads_wait_until_their_new_block_is_saved() {
    let mut rt = runtime();
    let block = rt.state.records.iter().find(|(table, _, record)| *table == "block" && record.value["type"] == "text")
        .map(|(_, id, _)| id.to_owned()).unwrap();
    let path = std::path::PathBuf::from("/tmp/pasted.png");
    rt.update(|s, tx| {
        s.pending_writes.insert("create".into(), [("block".to_owned(), block.clone())].into_iter().collect());
        s.upload_attachment(block.clone(), path.clone(), tx);
        s.upload_attachment(block.clone(), path.clone(), tx);
    });
    assert_eq!(rt.state.waiting_uploads, vec![(block.clone(), path.clone())]);
    rt.update(|s, tx| s.resume_uploads(&[], tx));
    assert_eq!(rt.state.waiting_uploads.len(), 1, "still unsaved");
    rt.update(|s, tx| {
        s.pending_writes.clear();
        s.resume_uploads(&[("block".into(), block.clone())], tx);
    });
    assert!(rt.state.waiting_uploads.is_empty());
    assert_eq!(rt.state.records.block(&block).unwrap().format()["rotion_upload_status"], "failed");
}
#[test]
fn teamspace_is_the_first_breadcrumb_for_its_pages() {
    use crate::tabs::Location;
    let mut rt = runtime();
    rt.update(|s, tx| s.open_location(Location::Page("page-team".into()), false, tx));
    rt.frame(0.1);
    assert_eq!(shell::owning_team(&rt.state, "page-team").as_deref(), Some("team-1"));
    assert!(rt.find("crumb-team-team-1").is_some());
    assert_eq!(rt.state.tabs.active_tab().unwrap().current().unwrap().location, Location::Page("page-team".into()));
    // A private page outside every teamspace still starts with the workspace.
    rt.update(|s, tx| s.open_location(Location::Page("page-home".into()), false, tx));
    rt.frame(0.2);
    assert!(rt.find("crumb-workspace").is_some());
    assert!(rt.find("crumb-team-team-1").is_none());
}

#[test]
fn teamspace_name_and_icon_refresh_from_sync() {
    use crate::sidebar_tree::{SectionKind, section_rows};
    let mut rt = runtime();
    rt.update(|s, tx| {
        s.apply_job(
            crate::sync::JobKind::SidebarRecords(vec![("team".into(), "team-1".into())]),
            Ok(serde_json::json!({"recordMap": {"team": {"team-1": {"value": {"value": {
                "id": "team-1", "space_id": "space-1", "version": 2,
                "name": [["Engineering"]], "icon": "</>", "team_pages": ["page-team"]
            }}}}}})),
            tx,
        );
    });
    rt.frame(0.1);
    let view = rt.state.records.space_view("sv-1").unwrap();
    let rows = section_rows(&rt.state.records, SectionKind::Teamspaces, Some(&view), &rt.state.sidebar);
    assert_eq!(rows[0].title, "Engineering");
    assert_eq!(rows[0].icon.as_deref(), Some("</>"));
}

#[test]
fn locked_page_shows_indicator_and_is_read_only() {
    let mut rt = runtime();
    rt.update(|s, _| {
        let format = serde_json::json!({"block_locked": true, "page_icon": "🏠"});
        s.records.apply_operations(&[notion_model::Operation::update(
            notion_model::Pointer::new("block", "page-home", Some("space-1".into())),
            serde_json::json!({"format": format}),
        )]).unwrap();
    });
    rt.frame(0.1);
    assert!(rt.find("page-locked").is_some());
    assert!(rt.state.page_locked("page-home"));
    assert!(rt.state.editor_read_only());
    // A private unlocked page is editable and has no lock badge.
    rt.update(|s, tx| s.open_location(crate::tabs::Location::Page("page-notes".into()), false, tx));
    rt.frame(0.2);
    assert!(rt.find("page-locked").is_none());
    assert!(!rt.state.editor_read_only());
}

#[test]
fn background_polls_and_cached_reloads_do_not_spin_the_sync_icon() {
    let mut rt = runtime();
    rt.update(|s, _| {
        s.sync.jobs.insert(900, crate::sync::JobKind::SyncRecords(vec!["page-home".into()]));
        s.sync.jobs.insert(901, crate::sync::JobKind::LoadPage("page-home".into()));
    });
    assert!(!shell::sync_syncing(&rt.state), "complete cached page stays synced");
    // A page whose content is actually missing still shows syncing while it loads.
    rt.update(|s, _| {
        s.records.remove("block", "b-intro");
    });
    assert!(shell::sync_syncing(&rt.state));
}
#[test]
fn locked_page_editor_ignores_paste() {
    let mut state = AppState::new();
    scene::install_world(&mut state);
    let mut crdt = notion_model::CrdtText::empty();
    crdt.insert_text(&notion_model::ClientId::new(), 0, "Hello").unwrap();
    state.records.insert(notion_model::Pointer::block("b-intro", "space-1"), notion_model::Record::new(serde_json::json!({
        "id": "b-intro", "type": "text", "alive": true, "version": 100,
        "space_id": "space-1", "parent_id": "page-home", "parent_table": "block",
        "properties": { "title": [["Hello"]] },
        "crdt_data": crdt.to_data(), "crdt_format_version": 1
    }), None));
    state.records.apply_operations(&[notion_model::Operation::update(
        notion_model::Pointer::new("block", "page-home", Some("space-1".into())),
        serde_json::json!({"format": {"block_locked": true}}),
    )]).unwrap();
    let mut rt = Runtime::new(state, shell::root_view, (1280.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let (x, y) = rt.find("text-b-intro").expect("visible editor block");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    rt.paste(" pasted");
    rt.frame(0.1);
    let text = rt.state.records.block("b-intro").unwrap().crdt().unwrap().visible_text();
    assert_eq!(text, "Hello", "a locked page ignores edits");
}

/// A page inside columns, callouts or toggles: only real pages in the path.
fn install_nested_subpage(s: &mut AppState, layout: &[(&str, &str)]) {
    let mut insert = |id: &str, kind: &str, parent: &str, title: &str| {
        s.records.insert(notion_model::Pointer::block(id, "space-1"), notion_model::Record::new(serde_json::json!({
            "id": id, "type": kind, "alive": true, "version": 1, "space_id": "space-1",
            "parent_id": parent, "parent_table": "block", "properties": {"title": [[title]]},
        }), None));
    };
    let mut parent = "page-home";
    for &(id, kind) in layout {
        insert(id, kind, parent, "Layout text");
        parent = id;
    }
    insert("page-nested", "page", parent, "D1OSCUR3S");
}

#[test]
fn breadcrumb_skips_layout_blocks_around_nested_pages() {
    for layout in [
        &[("lay-cols", "column_list"), ("lay-col", "column")][..],
        &[("lay-callout", "callout")][..],
        &[("lay-toggle", "toggle"), ("lay-cols", "column_list"), ("lay-col", "column")][..],
    ] {
        let mut s = AppState::new();
        scene::install_world(&mut s);
        install_nested_subpage(&mut s, layout);
        let chain = shell::breadcrumb_chain(&s, "page-nested");
        assert_eq!(chain, vec![("page-home".into(), "Home".into()), ("page-nested".into(), "D1OSCUR3S".into())], "{layout:?}");
    }
}

#[test]
fn quick_find_path_skips_layout_blocks_and_follows_database_rows() {
    let mut s = AppState::new();
    scene::install_world(&mut s);
    install_nested_subpage(&mut s, &[("lay-toggle", "toggle"), ("lay-cols", "column_list"), ("lay-col", "column")]);
    let hit = crate::quick_find::local_hits(&s, "D1OSCUR3S").into_iter().find(|hit| hit.page_id == "page-nested").unwrap();
    assert_eq!(hit.breadcrumb.as_deref(), Some("Home"));

    let row_title = s.records.display_title("row-1");
    let row = crate::quick_find::local_hits(&s, &row_title).into_iter().find(|hit| hit.page_id == "row-1").unwrap();
    let path = row.breadcrumb.expect("database row path");
    assert!(path.starts_with("Tasks"), "{path}");
}

#[test]
fn quick_find_remote_hits_show_the_cached_path() {
    let mut s = AppState::new();
    scene::install_world(&mut s);
    let response = serde_json::json!({ "results": [{ "id": "row-1", "highlight": {} }], "recordMap": {} });
    let hits = crate::quick_find::parse_remote(&s, &response);
    let path = hits[0].breadcrumb.as_deref().expect("remote hit path");
    assert!(path.starts_with("Tasks"), "{path}");

    let response = serde_json::json!({ "results": [{ "id": "unknown", "highlight": { "pathText": "Elsewhere" } }], "recordMap": {} });
    assert_eq!(crate::quick_find::parse_remote(&s, &response)[0].breadcrumb.as_deref(), Some("Elsewhere"));
}
