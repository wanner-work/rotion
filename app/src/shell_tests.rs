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
