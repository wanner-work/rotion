use super::*;
use crate::tabs::{Entry, Location};
use notion_model::{Pointer, Record};
use serde_json::json;

fn moved(id: &str) -> MovedTab {
    MovedTab { entries: vec![Entry { database_origin: None, location: Location::Page(id.into()), scroll_y: 12.0 }], cursor: 0, pinned: false }
}

fn reset() {
    with(|b| *b = Bridge::default());
}

fn second(id: u32) -> AppState {
    let mut s = AppState::new();
    s.role = Role::Second(id);
    s
}

/// Only one window holds the shared state at a time; with second windows open it travels
/// through the stash between turns, and a change in one window marks every other one dirty.
#[test]
fn shared_state_moves_into_the_window_whose_turn_it_is() {
    reset();
    let mut main = AppState::new();
    main.phase = Phase::Ready;
    main.records.insert(Pointer::block("p", "space"), Record::new(json!({"id": "p", "version": 1}), None));
    let (mut one, mut two) = (second(1), second(2));

    // Alone, the main window keeps everything.
    enter_turn(&mut main);
    leave_turn(&mut main);
    assert!(main.records.get("block", "p").is_some());

    with(|b| {
        b.seconds.insert(1, Link::default());
        b.seconds.insert(2, Link::default());
    });
    enter_turn(&mut main);
    leave_turn(&mut main);
    assert!(main.records.get("block", "p").is_none(), "stashed after the turn");
    assert_eq!(main.phase, Phase::Launching);

    enter_turn(&mut one);
    assert_eq!(one.phase, Phase::Ready);
    assert!(one.records.get("block", "p").is_some());
    one.records.insert(Pointer::block("q", "space"), Record::new(json!({"id": "q", "version": 1}), None));
    leave_turn(&mut one);
    assert!(with(|b| b.dirty_main), "the main window hears of the change");
    assert!(with(|b| b.seconds[&2].dirty), "so does the other second window");
    assert!(!with(|b| b.seconds[&1].dirty));

    enter_turn(&mut two);
    assert!(two.records.get("block", "q").is_some());
    // A turn that only borrows the records mutably changes nothing for the others.
    let _ = &mut *two.records;
    with(|b| b.dirty_main = false);
    leave_turn(&mut two);
    assert!(!with(|b| b.dirty_main));

    // The second windows close: their last turns hand everything back, the main keeps it.
    enter_turn(&mut one);
    with(|b| b.seconds.clear());
    leave_turn(&mut one);
    enter_turn(&mut main);
    leave_turn(&mut main);
    assert!(main.records.get("block", "q").is_some());
    assert_eq!(main.phase, Phase::Ready);
    // A late turn of a closed window takes nothing.
    enter_turn(&mut two);
    leave_turn(&mut two);
    assert_eq!(two.phase, Phase::Launching);
    assert_eq!(main.phase, Phase::Ready);
    reset();
}

/// The second windows' tabs are saved with the main strip, so a quit keeps them.
#[test]
fn second_window_tabs_are_saved_with_the_main_strip() {
    reset();
    with(|b| {
        b.seconds.insert(1, Link::default());
        b.seconds.insert(2, Link::default());
    });
    for (id, page) in [(1, "b"), (2, "d")] {
        let mut s = second(id);
        s.tabs_space = Some("space".into());
        s.tabs.new_tab();
        s.tabs.insert_moved(moved(page), None, true);
        s.persist_tabs();
    }
    with(|b| b.to_main.push((Some("space".into()), moved("c"), None)));
    let ids: Vec<String> = second_tabs_for(Some("space")).iter().map(|t| t.entries[0].location.page_id().to_owned()).collect();
    assert_eq!(ids, ["b", "d", "c"]);
    assert!(second_tabs_for(Some("other")).is_empty());
    reset();
}

/// A window carried by its tab, or torn out under the pointer, keeps the grabbed point there.
#[test]
fn a_dragged_window_keeps_the_grab_under_the_pointer() {
    assert_eq!(frame_under((1000, 600), [100.0, 20.0], 2.0), (800, 560));
}
