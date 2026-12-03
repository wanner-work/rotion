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
    for tab in ["tab-1", "tab-0"] {
        let (tx, ty) = rt.find(tab).unwrap();
        rt.pointer_down(tx, ty);
        rt.pointer_up(tx, ty);
        rt.frame(t);
        t += 0.02;
        if tab == "tab-0" {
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