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

fn strip(ids: &[&str]) -> Tabs {
    let mut tabs = Tabs::default();
    for id in ids {
        tabs.open_new(page(id));
    }
    tabs
}

fn order(tabs: &Tabs) -> Vec<String> {
    tabs.tabs.iter().map(|tab| tab.current().unwrap().location.page_id().to_owned()).collect()
}

#[test]
fn move_tab_reorders_and_keeps_active() {
    let mut tabs = strip(&["a", "b", "c", "d"]);
    tabs.activate(1);
    assert!(tabs.move_tab(1, 4));
    assert_eq!(order(&tabs), ["a", "c", "d", "b"]);
    assert_eq!(tabs.active, 3);
    assert!(tabs.move_tab(2, 0));
    assert_eq!(order(&tabs), ["d", "a", "c", "b"]);
    assert_eq!(tabs.active, 3);
    assert!(!tabs.move_tab(1, 2), "dropping right after itself is a no-op");
}

#[test]
fn pinned_tabs_stay_first() {
    let mut tabs = strip(&["a", "b", "c", "d"]);
    tabs.activate(2);
    assert_eq!(tabs.set_pinned(2, true), Some(0));
    assert_eq!(order(&tabs), ["c", "a", "b", "d"]);
    assert_eq!(tabs.active, 0);
    assert_eq!(tabs.set_pinned(3, true), Some(1));
    assert_eq!(order(&tabs), ["c", "d", "a", "b"]);
    assert_eq!(tabs.pinned_count(), 2);
    // Unpinned tabs can't move in front of pinned ones, nor pinned ones behind.
    tabs.move_tab(3, 0);
    assert_eq!(order(&tabs), ["c", "d", "b", "a"]);
    tabs.move_tab(0, 4);
    assert_eq!(order(&tabs), ["d", "c", "b", "a"]);
    // Unpinning puts the tab first among the unpinned ones.
    assert_eq!(tabs.set_pinned(0, false), Some(1));
    assert_eq!(order(&tabs), ["c", "d", "b", "a"]);
    assert_eq!(tabs.pinned_count(), 1);
}

#[test]
fn pins_survive_a_restore() {
    let mut tabs = strip(&["a", "b", "c"]);
    tabs.set_pinned(2, true);
    let json = serde_json::to_string(&tabs.snapshot()).unwrap();
    let restored = Tabs::restore(serde_json::from_str(&json).unwrap());
    assert_eq!(order(&restored), ["c", "a", "b"]);
    assert!(restored.tabs[0].pinned && !restored.tabs[1].pinned);
    // Older snapshots without the field restore unpinned.
    let old: TabsSnapshot = serde_json::from_str(r#"{"entries":[[[{"location":{"Page":"a"}}],0]],"active":0}"#).unwrap();
    assert!(!Tabs::restore(old).tabs[0].pinned);
}

/// ⌘⇧T brings closed tabs back most recent first, in their old slot, with their history.
#[test]
fn reopen_closed_tabs_in_order_with_history() {
    let mut tabs = Tabs::default();
    tabs.open(page("a"));
    tabs.open_new(page("b"));
    tabs.active_tab_mut().unwrap().navigate(page("b2"));
    tabs.open_new(page("c"));
    tabs.close(1); // b → b2
    tabs.close(1); // c
    assert_eq!(tabs.tabs.len(), 1);
    assert!(tabs.reopen_closed());
    assert_eq!(tabs.tabs.len(), 2);
    assert_eq!(tabs.active, 1);
    assert_eq!(tabs.active_tab().unwrap().current().unwrap().location, page("c"));
    assert!(tabs.reopen_closed());
    assert_eq!(tabs.active, 1, "back in its old slot, before c");
    let tab = tabs.active_tab_mut().unwrap();
    assert_eq!(tab.current().unwrap().location, page("b2"));
    assert_eq!(tab.go(false).unwrap().location, page("b"), "history comes back too");
    assert!(!tabs.reopen_closed(), "nothing left");
    assert_eq!(tabs.tabs.len(), 3);
}

/// Closing the last tab leaves an empty one; ⌘⇧T replaces it instead of adding a tab.
#[test]
fn reopen_replaces_the_empty_tab_left_by_closing_the_last() {
    let mut tabs = Tabs::default();
    tabs.open(page("a"));
    tabs.close(0);
    assert!(tabs.tabs[0].entries.is_empty());
    tabs.close(0); // the empty tab is not remembered
    assert!(tabs.reopen_closed());
    assert_eq!(tabs.tabs.len(), 1);
    assert_eq!(tabs.active_tab().unwrap().current().unwrap().location, page("a"));
    assert!(!tabs.reopen_closed());
}

#[test]
fn background_tabs_do_not_change_the_active_tab() {
    let mut tabs = Tabs::default();
    tabs.open(page("a"));
    tabs.open_background(page("b"));
    tabs.open_background(page("c"));
    assert_eq!(tabs.tabs.len(), 3);
    assert_eq!(tabs.active, 0);
    assert_eq!(tabs.tabs[2].current().unwrap().location, page("c"));

    // With only the empty tab left, the page takes its place.
    let mut tabs = Tabs::default();
    tabs.new_tab();
    tabs.open_background(page("a"));
    assert_eq!(tabs.tabs.len(), 1);
    assert_eq!(tabs.active_tab().unwrap().current().unwrap().location, page("a"));
}

#[test]
fn a_tab_moves_out_and_in_with_its_history() {
    let mut tabs = Tabs::default();
    tabs.open(page("a"));
    tabs.tabs[0].navigate(page("b"));
    tabs.open_new(page("c"));
    let moved = tabs.take(0).unwrap();
    assert_eq!(moved.entries.len(), 2);
    assert_eq!(moved.cursor, 1);
    assert_eq!(tabs.tabs.len(), 1);
    assert_eq!(tabs.active, 0);
    assert!(!tabs.reopen_closed(), "a moved tab is not a closed one");

    // The other strip: its empty tab makes room.
    let mut other = Tabs::default();
    other.new_tab();
    other.insert_moved(moved, None, true);
    assert_eq!(other.tabs.len(), 1);
    assert_eq!(other.tabs[0].current().unwrap().location, page("b"));
    other.tabs[0].go(false);
    assert_eq!(other.tabs[0].current().unwrap().location, page("a"));

    // Taking the last tab leaves an empty one.
    let last = tabs.take(0).unwrap();
    assert_eq!(tabs.tabs.len(), 1);
    assert!(tabs.tabs[0].current().is_none());

    // Without activation the selected tab stays selected; pinned tabs join the pinned group.
    other.insert_moved(last, None, false);
    assert_eq!(other.active, 0);
    let mut pinned = other.take(1).unwrap();
    pinned.pinned = true;
    other.insert_moved(pinned, None, true);
    assert_eq!(other.active, 0);
    assert!(other.tabs[0].pinned);
    assert_eq!(other.tabs[0].current().unwrap().location, page("c"));
}

#[test]
fn a_moved_tab_lands_at_the_slot_within_its_group() {
    let mut tabs = Tabs::default();
    tabs.open(page("a"));
    tabs.open_new(page("b"));
    tabs.set_pinned(0, true);
    let moved = |id: &str| MovedTab { entries: vec![Entry { database_origin: None, location: page(id), scroll_y: 0.0 }], cursor: 0, pinned: false };
    tabs.insert_moved(moved("x"), Some(1), true);
    let ids: Vec<_> = tabs.tabs.iter().map(|t| t.current().unwrap().location.page_id().to_owned()).collect();
    assert_eq!(ids, ["a", "x", "b"]);
    assert_eq!(tabs.active, 1);
    // Not before the pinned tabs.
    tabs.insert_moved(moved("y"), Some(0), false);
    let ids: Vec<_> = tabs.tabs.iter().map(|t| t.current().unwrap().location.page_id().to_owned()).collect();
    assert_eq!(ids, ["a", "y", "x", "b"]);
    assert_eq!(tabs.active, 2, "the selected tab stays selected");
}
