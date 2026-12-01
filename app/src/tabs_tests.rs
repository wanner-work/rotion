use super::*;

fn page(id: &str) -> Location {
    Location::Page(id.into())
}

fn tab() -> Tab {
    Tab::new(1, Some(page("a")))
}

#[test]
fn navigate_pushes_history() {
    let mut tab = tab();
    tab.navigate(page("b"));
    tab.navigate(page("c"));
    assert_eq!(tab.entries.len(), 3);
    assert_eq!(tab.cursor, 2);
    assert_eq!(tab.current().unwrap().location, page("c"));
}

#[test]
fn same_location_is_a_no_op() {
    let mut tab = tab();
    tab.navigate(page("a"));
    assert_eq!(tab.entries.len(), 1);
}

#[test]
fn back_forward_moves_cursor() {
    let mut tab = tab();
    tab.navigate(page("b"));
    tab.navigate(page("c"));
    assert_eq!(tab.go(false).unwrap().location, page("b"));
    assert_eq!(tab.go(false).unwrap().location, page("a"));
    assert!(tab.go(false).is_none()); // at the start
    assert_eq!(tab.go(true).unwrap().location, page("b"));
    assert_eq!(tab.go(true).unwrap().location, page("c"));
    assert!(tab.go(true).is_none()); // at the end
}

#[test]
fn navigate_truncates_forward_history() {
    let mut tab = tab();
    tab.navigate(page("b"));
    tab.go(false);
    assert_eq!(tab.current().unwrap().location, page("a"));
    tab.navigate(page("d"));
    assert_eq!(tab.entries.len(), 2);
    assert_eq!(tab.current().unwrap().location, page("d"));
}

#[test]
fn editor_follows_navigation() {
    let mut tab = tab();
    assert_eq!(tab.editor.page_id(), "a");
    tab.navigate(page("b"));
    assert_eq!(tab.editor.page_id(), "b");
    tab.go(false);
    assert_eq!(tab.editor.page_id(), "a");
}

#[test]
fn scroll_is_saved_and_restored() {
    let mut tab = tab();
    tab.editor.set_scroll_y(120.0);
    tab.save_scroll();
    assert_eq!(tab.entries[0].scroll_y, 120.0);
    tab.navigate(page("b"));
    assert_eq!(tab.current().unwrap().scroll_y, 0.0);
    assert_eq!(tab.editor.scroll_y(), 0.0);
    tab.go(false);
    assert_eq!(tab.editor.scroll_y(), 120.0);
}

#[test]
fn open_and_new_tabs() {
    let mut tabs = Tabs::default();
    tabs.open(page("a"));
    tabs.open(page("b"));
    assert_eq!(tabs.tabs.len(), 1);
    tabs.open_new(page("c"));
    assert_eq!(tabs.tabs.len(), 2);
    assert_eq!(tabs.active, 1);
    assert_eq!(tabs.active_tab().unwrap().current().unwrap().location, page("c"));
    tabs.active = 0;
    tabs.close(1);
    assert_eq!(tabs.tabs.len(), 1);
    assert_eq!(tabs.active, 0);
}

#[test]
fn closing_last_tab_yields_fresh_tab() {
    let mut tabs = Tabs::default();
    tabs.open(page("a"));
    assert_eq!(tabs.tabs.len(), 1);
    tabs.close(0);
    assert_eq!(tabs.tabs.len(), 1);
    assert!(tabs.tabs[0].entries.is_empty());
}

#[test]
fn recent_locations_dedupe_across_tabs() {
    let mut tabs = Tabs::default();
    tabs.open(page("a"));
    tabs.active_tab_mut().unwrap().navigate(page("b"));
    tabs.open_new(page("a"));
    let recent = tabs.recent_locations(5);
    assert_eq!(recent.len(), 2);
    assert_eq!(recent[0], page("a"));
    assert_eq!(recent[1], page("b"));
}

#[test]
fn empty_tab_can_search_recent_and_navigate_history() {
    let mut tabs = Tabs::default();
    tabs.open(page("a"));
    tabs.new_tab();
    assert_eq!(tabs.recent_locations(5), vec![page("a")]);
    assert!(tabs.active_tab_mut().unwrap().go(true).is_none());
    assert!(tabs.active_tab_mut().unwrap().go(false).is_none());
}

#[test]
fn snapshot_round_trips() {
    let mut tabs = Tabs::default();
    tabs.open(page("a"));
    tabs.active_tab_mut().unwrap().navigate(page("b"));
    tabs.active_tab_mut().unwrap().go(false);
    tabs.open_new(page("c"));
    let snapshot = serde_json::to_string(&tabs.snapshot()).unwrap();
    let restored = Tabs::restore(serde_json::from_str(&snapshot).unwrap());
    assert_eq!(restored.tabs.len(), 2);
    assert_eq!(restored.active, 1);
    assert_eq!(restored.tabs[0].entries.len(), 2);
    assert_eq!(restored.tabs[0].cursor, 0);
    assert_eq!(restored.tabs[0].current().unwrap().location, page("a"));
    assert_eq!(restored.tabs[0].editor.page_id(), "a");
    assert_eq!(restored.tabs[1].current().unwrap().location, page("c"));
}
