//! Headless scenes (AppSpec::scenes) with fake data, so the shell can be
//! verified without a session: onboarding, the full shell, quick find and
//! a database view. Run with --snap <png> --scene <name>.

use crate::state::{AppState, Phase, SpaceInfo};
use crate::tabs::Location;
use notion_api::Session;
use serde_json::json;

pub fn scenes() -> &'static [(&'static str, fn(&mut AppState))] {
    static SCENES: std::sync::OnceLock<Vec<(&'static str, fn(&mut AppState))>> = std::sync::OnceLock::new();
    SCENES.get_or_init(all_scenes)
}

fn all_scenes() -> Vec<(&'static str, fn(&mut AppState))> {
    let mut scenes: Vec<(&'static str, fn(&mut AppState))> = vec![
        ("onboarding", onboarding),
        ("onboarding-token", onboarding_token),
        ("shell", shell),
        ("sidebar-dnd", crate::sidebar_dnd::fixture),
        ("many-tabs", many_tabs),
        ("second-window", second_window),
        ("second-window-menu", second_window_menu),
        ("workspaces", workspaces),
        ("page-icon-image", page_icon_image),
        ("page-icon-notion", page_icon_notion),
        ("sync-info", sync_info),
        ("slash", slash),
        ("block-menu", block_menu),
        ("block-menu-turn", block_menu_turn),
        ("block-menu-color", block_menu_color),
        ("no-tabs", no_tabs),
        ("launching", launching),
        ("loading", loading),
        ("refreshing", refreshing),
        ("quick-find", quick_find),
        ("searching", searching),
        ("db", db),
        ("db-menu", db_menu),
        ("db-more", db_more),
        ("db-dates", db_dates),
        ("db-new-tab", db_new_tab),
        ("db-props", crate::db::properties_scene::install),
        ("db-props-expanded", crate::db::properties_scene::expanded),
        ("cached", cached),
        ("blocks", crate::blocks_scene::install),
        ("columns", crate::columns_scene::install),
        ("move-prompt", move_prompt),
        ("showcase", crate::showcase_scene::page),
        ("showcase-db", crate::showcase_scene::database),
        ("showcase-weekly", crate::showcase_scene::weekly),
        ("showcase-roadmap", crate::showcase_scene::roadmap),
        ("showcase-toggle", crate::showcase_scene::toggle_closed),
        ("move-prompt-dark-error", move_prompt_error),
        ("update-ready", update_ready),
        ("whats-new", whats_new),
        ("images", crate::image_blocks::scene::page),
        ("images-wide", crate::image_blocks::scene::wide),
        ("image-viewer", crate::image_blocks::scene::viewer),
        ("files", crate::file_blocks::scene::page),
        ("toc", crate::toc_scene::install),
        ("cover", crate::covers::scene::cover),
        ("cover-hover", crate::covers::scene::cover_hover),
        ("cover-picker", crate::covers::scene::cover_picker),
        ("cover-reposition", crate::covers::scene::cover_reposition),
        ("cover-add", crate::covers::scene::cover_add),
        ("full-width", crate::page_scene::full_width),
        ("page-menu", crate::page_scene::page_menu),
    ];
    scenes.extend_from_slice(crate::db::views_scene::SCENES);
    scenes
}

/// A far-future expiry so the re-login banner stays away.
fn far_future_session() -> Session {
    let mut session = Session::new("fake-token", "user-1");
    session.expires_at = Some(now_secs() + 300 * 24 * 3600);
    session
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Installs the whole fake world into the state (records, spaces, tabs).
pub fn install_world(s: &mut AppState) {
    s.phase = Phase::Ready;
    s.session = Some(far_future_session());
    s.client_id = Some(notion_model::ClientId::new());
    s.merge_records(&world());
    s.spaces = vec![SpaceInfo {
        id: "space-1".into(),
        name: "Wanner Lab".into(),
        icon: Some("🏠".into()),
        space_view_id: Some("sv-1".into()),
    }];
    s.active_space = Some("space-1".into());
    s.sidebar.expanded.insert("page-projects".into());
    s.toggles_open.insert("b-toggle".into());
    s.tabs = crate::tabs::Tabs::default();
    crate::flows::set_tab_location(s, Location::Page("page-home".into()));
    s.tabs.open_new(Location::Db("page-db".into()));
    s.tabs.active = 0;
    s.flattened = crate::page_host::flattened_blocks(s);
}

fn onboarding(s: &mut AppState) {
    s.phase = Phase::Onboarding;
}

/// The token fallback opened, with an error, so the form and its how-to can be checked.
fn onboarding_token(s: &mut AppState) {
    s.phase = Phase::Onboarding;
    s.onboarding.show_token = true;
    s.onboarding.error = Some("Both token_v2 and user id are required".to_owned());
}

fn shell(s: &mut AppState) {
    install_world(s);
}

/// The titlebar's update button with a staged release.
fn update_ready(s: &mut AppState) {
    install_world(s);
    s.updater.status = crate::updater::Status::Ready { version: "0.6.3".into() };
}

/// The "What's new" dialog after an update, over the shell.
fn whats_new(s: &mut AppState) {
    install_world(s);
    s.updater.whats_new.releases = Some(crate::whats_new::sample());
}

fn many_tabs(s: &mut AppState) {
    install_world(s);
    for location in [
        Location::Page("page-projects".into()),
        Location::Page("page-roadmap".into()),
        Location::Page("page-lab".into()),
        Location::Page("page-notes".into()),
        Location::Page("page-child".into()),
        Location::Page("page-team".into()),
    ] {
        s.tabs.open_new(location);
    }
    s.tabs.active = 2;
    s.flattened = crate::page_host::flattened_blocks(s);
}

/// The reduced second window: tabs with "+", the way back to the main window, the page.
fn second_window(s: &mut AppState) {
    install_world(s);
    s.role = crate::windows::Role::Second(1);
    s.sidebar_hidden = true;
    s.tabs.open_new(Location::Page("page-roadmap".into()));
    s.flattened = crate::page_host::flattened_blocks(s);
}

/// The second window's tab menu ("Move to main window").
fn second_window_menu(s: &mut AppState) {
    second_window(s);
    s.tab_menu = Some(1);
}

fn loading(s: &mut AppState) {
    install_world(s);
    crate::flows::set_tab_location(s, Location::Page("missing-page".into()));
}

fn refreshing(s: &mut AppState) {
    install_world(s);
    s.sync.jobs.insert(500, crate::sync::JobKind::SyncRecords(vec!["page-home".into()]));
    s.sync.jobs.insert(501, crate::sync::JobKind::LoadPage("page-projects".into()));
    s.sync.jobs.insert(502, crate::sync::JobKind::SidebarRecords(vec![("block".into(), "missing-row".into())]));
    s.merge_records(&json!({"recordMap": {"space_view": {"sv-1": {"value": {"value": {"id":"sv-1", "version": 2, "space_id":"space-1", "bookmarked_pages":["page-projects"], "joined_teams":["team-1"], "private_pages":["page-home", "missing-row", "page-notes", "page-db"]}}}}}}));
}

fn workspaces(s: &mut AppState) {
    install_world(s);
    s.icons.fixture("https://example.com/icon.png", br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" rx="6" fill="#477adc"/><circle cx="16" cy="16" r="9" fill="#f7d57a"/></svg>"##);
    s.spaces.extend([
        SpaceInfo { id: "space-2".into(), name: "Image workspace".into(), icon: Some("https://example.com/icon.png".into()), space_view_id: None },
        SpaceInfo { id: "space-3".into(), name: "A workspace with a very long name that must not overflow the menu".into(), icon: None, space_view_id: None },
        SpaceInfo { id: "space-4".into(), name: "Built-in icon".into(), icon: Some("/icons/music_gray.svg".into()), space_view_id: None },
    ]);
    s.workspace_menu = true;
}

/// The Home page with an image icon (a URL), decoded offline: the 78 pt header icon, the
/// sidebar row, tab and breadcrumb.
fn page_icon_image(s: &mut AppState) {
    install_world(s);
    let url = "https://example.com/icon.png";
    s.icons.fixture(url, br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" rx="6" fill="#477adc"/><circle cx="16" cy="16" r="9" fill="#f7d57a"/></svg>"##);
    let mut home = s.records.get("block", "page-home").map(|r| r.value.clone()).unwrap_or_default();
    home["format"]["page_icon"] = json!(url);
    home["version"] = json!(home["version"].as_u64().unwrap_or(0) + 1);
    s.merge_records(&json!({"recordMap": {"block": {"page-home": {"value": {"value": home}}}}}));
}

/// Home with Notion's built-in `/icons/rocket_blue.svg`. Notion's drawings are not in the repo:
/// set `ROTION_ICON_FIXTURES` to a folder of `<name>_<color>.svg` files (from
/// www.notion.so/icons/…, `.dark.svg` for `?mode=dark`) to see them offline.
fn page_icon_notion(s: &mut AppState) {
    install_world(s);
    if let Some(dir) = std::env::var_os("ROTION_ICON_FIXTURES") {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            let Ok(bytes) = std::fs::read(entry.path()) else { continue };
            let url = match file.strip_suffix(".dark.svg") {
                Some(stem) => format!("/icons/{stem}.svg?mode=dark"),
                None => format!("/icons/{file}"),
            };
            s.icons.fixture(&url, &bytes);
        }
    }
    let mut home = s.records.get("block", "page-home").map(|r| r.value.clone()).unwrap_or_default();
    home["format"]["page_icon"] = json!("/icons/rocket_blue.svg");
    home["version"] = json!(home["version"].as_u64().unwrap_or(0) + 1);
    s.merge_records(&json!({"recordMap": {"block": {"page-home": {"value": {"value": home}}}}}));
}

fn launching(s: &mut AppState) {
    s.phase = crate::state::Phase::Launching;
}

fn no_tabs(s: &mut AppState) {
    install_world(s);
    while s.tabs.tabs.len() > 1 || s.tabs.tabs[0].current().is_some() {
        s.tabs.close(0);
    }
}

fn slash(s: &mut AppState) {
    install_world(s);
    if let Some(tab) = s.tabs.active_tab_mut() {
        tab.editor.open_slash_for_scene("b-intro");
    }
}

fn block_menu(s: &mut AppState) {
    install_world(s);
    if let Some(tab) = s.tabs.active_tab_mut() {
        tab.editor.open_block_menu_for_scene("b-intro", None);
    }
}

fn block_menu_turn(s: &mut AppState) {
    install_world(s);
    if let Some(tab) = s.tabs.active_tab_mut() {
        tab.editor.open_block_menu_for_scene("b-intro", Some("turn"));
    }
}

fn block_menu_color(s: &mut AppState) {
    install_world(s);
    if let Some(tab) = s.tabs.active_tab_mut() {
        tab.editor.open_block_menu_for_scene("b-intro", Some("color"));
    }
}

fn sync_info(s: &mut AppState) {
    install_world(s);
    s.wq.pending = 2;
    s.last_synced_at = Some(std::time::SystemTime::now());
    s.sync_info = true;
}

fn quick_find(s: &mut AppState) {
    install_world(s);
    s.quick_find.open(false);
    s.quick_find.query.replace_text("no");
    s.quick_find_changed();
}

fn searching(s: &mut AppState) {
    quick_find(s);
    s.quick_find.remote.request((), |_| {
        std::thread::sleep(std::time::Duration::from_secs(2));
        ("no".into(), serde_json::Value::Null)
    });
}

fn db(s: &mut AppState) {
    install_world(s);
    crate::flows::set_tab_location(s, Location::Db("page-db".into()));
    let mut state = crate::db::DbState::default();
    state.rows = vec!["row-1".into(), "row-2".into(), "row-3".into()];
    state.loading = false;
    for id in &state.rows {
        let title = s.records.block(id).unwrap().title();
        let mut crdt = notion_model::CrdtText::for_block_property(id, "title");
        crdt.insert_text(&s.edit_context().client_id, 0, &title).unwrap();
        s.records.apply_operations(&[notion_model::Operation::update(notion_model::Pointer::block(id, "space-1"), json!({"crdt_data":crdt.to_data(), "crdt_format_version":1}))]).unwrap();
    }
    s.db.insert("page-db".into(), state);
}

/// The database with more rows on the server: the "Load more" row shows.
fn db_more(s: &mut AppState) {
    db(s);
    if let Some(state) = s.db.get_mut("page-db") {
        state.has_more = true;
        state.compiled = Some(json!({"loader": {"reducers": {"collection_group_results": {"type": "results", "limit": 3}}}}));
        state.page_size = 3;
    }
}

fn db_dates(s: &mut AppState) {
    db(s);
    use notion_model::{Operation, Pointer};
    s.records.apply_operations(&[
        Operation::new(Pointer::new("collection", "col-1", None), &["schema"], "update", json!({"created":{"name":"Created","type":"created_time"},"edited":{"name":"Edited","type":"last_edited_time"}})),
        Operation::new(Pointer::new("collection_view", "view-1", None), &["format"], "update", json!({"table_properties":[{"property":"due","visible":true,"width":190},{"property":"created","visible":true,"width":230},{"property":"edited","visible":true,"width":230}]})),
        Operation::update(Pointer::block("row-1", "space-1"), json!({"created_time":1796194343932_u64,"last_edited_time":1796201543932_u64})),
        Operation::update(Pointer::block("row-2", "space-1"), json!({"created_time":1796194343932_u64,"properties":{"title":[["Polish the sidebar"]],"due":[["‣",[["d",{"start_date":"2026-12-02","start_time":"09:30","end_date":"2026-12-03","end_time":"10:00"}]]]]}})),
    ]).unwrap();
}

fn db_menu(s: &mut AppState) {
    db(s);
    s.db_menu = Some(crate::db::interactions::Menu { page: "row-1".into(), block: "page-db".into() });
}

fn db_new_tab(s: &mut AppState) {
    db(s);
    let ctx = s.edit_context();
    let action = notion_model::actions::create_database_page(&s.records, &ctx, "col-1", "view-1", "page-db", false, &s.db["page-db"].rows).unwrap();
    let page = action.transaction.operations[0].pointer.id.clone();
    action.apply(&mut s.records).unwrap();
    s.db.get_mut("page-db").unwrap().rows.insert(0, page.clone());
    s.tabs.open_new(Location::Page(page));
    s.tabs.active_tab_mut().unwrap().editor.focus_title();
}

/// The fake record map: a small workspace with pages, blocks, a team and
/// a database with three rows.
fn world() -> serde_json::Value {
    json!({
        "recordMap": {
            "space": {
                "space-1": { "value": { "value": { "id": "space-1", "version": 3, "name": [["Wanner Lab"]], "icon": "🏠" } } },
            },
            "user_root": {
                "user-1": { "value": { "value": {
                    "id": "user-1", "version": 1,
                    "space_view_pointers": [ { "id": "sv-1", "table": "space_view", "spaceId": "space-1" } ],
                } } },
            },
            "space_view": {
                "sv-1": { "value": { "value": {
                    "id": "sv-1", "version": 1, "space_id": "space-1",
                    "bookmarked_pages": ["page-projects"],
                    "joined_teams": ["team-1"],
                    "private_pages": ["page-home", "page-notes", "page-db"],
                } } },
            },
            "team": {
                "team-1": { "value": { "value": {
                    "id": "team-1", "version": 1, "name": [["Jugendgruppe"]],
                    "team_pages": ["page-team"],
                } } },
            },
            "collection": {
                "col-1": { "value": { "value": {
                    "id": "col-1", "version": 4, "name": [["Tasks"]],
                    "parent_id": "page-db", "parent_table": "block",
                    "schema": {
                        "title": { "name": "Name", "type": "title" },
                        "St:a": { "name": "Status", "type": "select", "options": [
                            { "id": "1", "color": "blue", "value": "In progress" },
                            { "id": "2", "color": "red", "value": "Blocked" },
                            { "id": "3", "color": "green", "value": "Done" },
                        ] },
                        "tgs": { "name": "Tags", "type": "multi_select", "options": [
                            { "id": "x", "color": "purple", "value": "design" },
                            { "id": "y", "color": "yellow", "value": "research" },
                        ] },
                        "due": { "name": "Due", "type": "date" },
                        "ok": { "name": "Done", "type": "checkbox" },
                        "pts": { "name": "Points", "type": "number" },
                    },
                } } },
            },
            "collection_view": {
                "view-1": { "value": { "value": {
                    "id": "view-1", "version": 2, "type": "table", "name": [["All tasks"]],
                    "format": { "table_properties": [
                        { "property": "St:a", "visible": true, "width": 130.0 },
                        { "property": "tgs", "visible": true, "width": 150.0 },
                        { "property": "due", "visible": true, "width": 160.0 },
                        { "property": "ok", "visible": true, "width": 80.0 },
                        { "property": "pts", "visible": true, "width": 80.0 },
                    ] },
                } } },
                "view-2": { "value": { "value": {
                    "id": "view-2", "version": 1, "type": "board", "name": [["By status"]],
                } } },
            },
            "block": {
                "page-home": { "value": { "value": {
                    "id": "page-home", "version": 30, "type": "page", "alive": true, "space_id": "space-1",
                    "parent_id": "space-1", "parent_table": "space",
                    "format": { "page_icon": "🏠" },
                    "properties": { "title": [["Home"]] },
                    "content": ["b-h1", "b-intro", "b-b1", "b-b2", "b-t1", "b-t2", "b-quote", "b-code", "b-div", "b-toggle", "b-child", "b-inline-db"],
                } } },
                "b-h1": { "value": { "value": { "id": "b-h1", "type": "header", "alive": true, "version": 2,
                    "properties": { "title": [["Welcome to Rotion"]] } } } },
                "b-intro": { "value": { "value": { "id": "b-intro", "type": "text", "alive": true, "version": 4,
                    "properties": { "title": [
                        ["This page is rendered "],
                        ["locally", [["c"]]],
                        [" from the record map, with "],
                        ["bold", [["b"]]],
                        [", "],
                        ["italic", [["i"]]],
                        [" and "],
                        ["red text", [["h", "red"]]],
                        ["."] ] } } } },
                "b-b1": { "value": { "value": { "id": "b-b1", "type": "bulleted_list", "alive": true, "version": 2,
                    "properties": { "title": [["Dense, keyboard-first chrome in Inter"]] } } } },
                "b-b2": { "value": { "value": { "id": "b-b2", "type": "bulleted_list", "alive": true, "version": 2,
                    "properties": { "title": [["Notion metrics for the page itself"]] } } } },
                "b-t1": { "value": { "value": { "id": "b-t1", "type": "to_do", "alive": true, "version": 3,
                    "properties": { "title": [["Ship the shell"]], "checked": [["Yes"]] } } } },
                "b-t2": { "value": { "value": { "id": "b-t2", "type": "to_do", "alive": true, "version": 1,
                    "properties": { "title": [["Wire the editor"]], "checked": [["No"]] } } } },
                "b-quote": { "value": { "value": { "id": "b-quote", "type": "quote", "alive": true, "version": 1,
                    "properties": { "title": [["Seiten erscheinen über den eigenen Layout-Renderer nur lesend."]] } } } },
                "b-code": { "value": { "value": { "id": "b-code", "type": "code", "alive": true, "version": 1,
                    "properties": { "title": [["let answer = 42;"]], "language": [["Rust"]] } } } },
                "b-div": { "value": { "value": { "id": "b-div", "type": "divider", "alive": true, "version": 1 } } },
                "b-toggle": { "value": { "value": { "id": "b-toggle", "type": "toggle", "alive": true, "version": 2,
                    "properties": { "title": [["Open questions"]] },
                    "content": ["b-toggle-child"] } } },
                "b-toggle-child": { "value": { "value": { "id": "b-toggle-child", "type": "text", "alive": true, "version": 1,
                    "properties": { "title": [["How does the editor land? (expand me)"]] } } } },
                "b-child": { "value": { "value": { "id": "b-child", "type": "page", "alive": true, "version": 5,
                    "parent_id": "page-home", "parent_table": "block",
                    "format": { "page_icon": "🌱" },
                    "properties": { "title": [["Seedlings"]] } } } },
                "b-inline-db": { "value": { "value": { "id": "b-inline-db", "type": "collection_view", "alive": true, "version": 3,
                    "collection_id": "col-1", "view_ids": ["view-1"] } } },
                "page-projects": { "value": { "value": {
                    "id": "page-projects", "version": 9, "type": "page", "alive": true, "space_id": "space-1",
                    "format": { "page_icon": "🚀" },
                    "properties": { "title": [["Projects"]] },
                    "content": ["page-roadmap", "page-lab"],
                } } },
                "page-roadmap": { "value": { "value": { "id": "page-roadmap", "version": 4, "type": "page", "alive": true,
                    "parent_id": "page-projects", "parent_table": "block",
                    "properties": { "title": [["Roadmap"]] } } } },
                "page-lab": { "value": { "value": { "id": "page-lab", "version": 4, "type": "page", "alive": true,
                    "parent_id": "page-projects", "parent_table": "block",
                    "format": { "page_icon": "🧪" },
                    "properties": { "title": [["Rotion Lab"]] } } } },
                "page-notes": { "value": { "value": { "id": "page-notes", "version": 2, "type": "page", "alive": true,
                    "format": { "page_icon": "📝" },
                    "properties": { "title": [["Notes"]] } } } },
                "page-team": { "value": { "value": { "id": "page-team", "version": 6, "type": "page", "alive": true,
                    "format": { "page_icon": "⚽" },
                    "properties": { "title": [["JGLU Sommer"]] } } } },
                "page-db": { "value": { "value": {
                    "id": "page-db", "version": 8, "type": "collection_view_page", "alive": true, "space_id": "space-1",
                    "format": { "page_icon": "✅" },
                    "properties": { "title": [["Tasks"]] },
                    "collection_id": "col-1",
                    "view_ids": ["view-1", "view-2"],
                } } },
                "row-1": { "value": { "value": { "id": "row-1", "type": "page", "alive": true, "version": 5,
                    "parent_id": "col-1", "parent_table": "collection",
                    "properties": {
                        "title": [["Wire the sync engine"]],
                        "St:a": [["1"]],
                        "tgs": [["x"], ["y"]],
                        "due": [["‣", [["d", { "start_date": "2026-12-02" }]]]],
                        "ok": [["No"]],
                        "pts": [["8"]]
                    } } } },
                "row-2": { "value": { "value": { "id": "row-2", "type": "page", "alive": true, "version": 3,
                    "parent_id": "col-1", "parent_table": "collection",
                    "properties": {
                        "title": [["Polish the sidebar"]],
                        "St:a": [["2"]],
                        "tgs": [["x"]],
                        "ok": [["No"]],
                        "pts": [["3"]]
                    } } } },
                "row-3": { "value": { "value": { "id": "row-3", "type": "page", "alive": true, "version": 3,
                    "parent_id": "col-1", "parent_table": "collection",
                    "properties": {
                        "title": [["Ship quick find"]],
                        "St:a": [["3"]],
                        "due": [["‣", [["d", { "start_date": "2026-11-28" }]]]],
                        "ok": [["Yes"]],
                        "pts": [["5"]]
                    } } } },
            },
        },
    })
}
/// Debug scene: renders real cached data, read-only and offline.
/// NR_DB_DIR = a COPY of a users/<id> store dir, NR_LOC = "page:<id>" | "db:<id>".
fn cached(s: &mut AppState) {
    let (Ok(dir), Ok(loc)) = (std::env::var("NR_DB_DIR"), std::env::var("NR_LOC")) else { return };
    let Ok(store) = notion_store::Store::open(std::path::Path::new(&dir)) else { return };
    let rows = store.handle().load_all_records().unwrap_or_default();
    let mut map = serde_json::Map::new();
    for row in rows {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&row.value_json) else { continue };
        let table = map.entry(row.table_name.clone()).or_insert_with(|| json!({}));
        table[row.id.as_str()] = json!({"spaceId": row.space_id, "value": {"value": value, "role": "editor"}});
    }
    s.phase = Phase::Ready;
    s.session = Some(far_future_session());
    s.client_id = Some(notion_model::ClientId::new());
    s.merge_records(&json!({ "recordMap": serde_json::Value::Object(map) }));
    let (kind, id) = loc.split_once(':').unwrap_or(("page", loc.as_str()));
    let location = if kind == "db" { Location::Db(id.to_owned()) } else { Location::Page(id.to_owned()) };
    s.active_space = s.records.get("block", id).and_then(|r| r.space_id()).map(str::to_owned);
    s.tabs = crate::tabs::Tabs::default();
    crate::flows::set_tab_location(s, location);
    s.tabs.active = 0;
    if kind == "db" {
        // Simulate a finished query: every cached row of the collection.
        if let Some(collection) = crate::db::collection_id(&s.records, id) {
            let rows: Vec<String> = s.records.table("block")
                .filter(|(_, r)| r.value["parent_id"].as_str() == Some(collection.as_str()))
                .map(|(rid, _)| rid.to_owned())
                .collect();
            let state = s.db.entry(id.to_owned()).or_default();
            state.rows = rows;
            state.loading = false;
        }
    }
    s.flattened = crate::page_host::flattened_blocks(s);
}

/// The "Move to Applications?" dialog over the shell, with the real app icon.
fn move_prompt(s: &mut AppState) {
    install_world(s);
    let icon = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/icon/rotion.icns")).ok();
    crate::updater::show_move_prompt(s, icon);
}

fn move_prompt_error(s: &mut AppState) {
    move_prompt(s);
    if let Some(p) = &mut s.updater.move_prompt {
        p.dont_ask = true;
        p.error = Some("Could not copy the app to Applications: Operation not permitted".into());
    }
}
