//! Favorites against the captured Notion web shapes (2026-12, saveTransactionsFanout).

use serde_json::json;

use super::{SPACE, context};
use crate::{Pointer, Record, RecordMap, actions};

fn map_with(favorites: &[&str]) -> RecordMap {
    let mut map = RecordMap::new();
    let view = Pointer::new("space_view", "view", Some(SPACE.into()));
    map.insert(view, Record::new(json!({ "id": "view", "bookmarked_pages": favorites, "version": 7 }), None));
    map
}

fn favorites(map: &RecordMap) -> Vec<String> {
    map.space_view("view").unwrap().bookmarked_pages().map(str::to_owned).collect()
}

#[test]
fn add_favorite_matches_captured_wire_shape() {
    let map = map_with(&["a"]);
    let action = actions::set_favorite(&map, &context(), "view", "page", true).unwrap();
    let wire = serde_json::to_value(&action.transaction).unwrap();
    assert_eq!(wire["spaceId"], SPACE);
    assert_eq!(wire["debug"]["userAction"], "TopbarFavoriteButton.handleBookmarkClick");
    // Exactly one op: no last_edited touch (the web client sends none).
    assert_eq!(wire["operations"], json!([{
        "pointer": { "id": "view", "table": "space_view", "spaceId": SPACE },
        "path": ["bookmarked_pages"], "command": "listBefore", "args": { "id": "page" },
    }]));
    assert!(action.follow_up.is_empty());
}

#[test]
fn remove_favorite_matches_captured_wire_shape() {
    let map = map_with(&["a", "page"]);
    let action = actions::set_favorite(&map, &context(), "view", "page", false).unwrap();
    let wire = serde_json::to_value(&action.transaction).unwrap();
    assert_eq!(wire["debug"]["userAction"], "TopbarFavoriteButton.handleUnbookmarkClick");
    assert_eq!(wire["operations"], json!([{
        "pointer": { "id": "view", "table": "space_view", "spaceId": SPACE },
        "path": ["bookmarked_pages"], "command": "listRemove", "args": { "id": "page" },
    }]));
}

#[test]
fn add_prepends_and_undo_removes() {
    let mut map = map_with(&["a", "b"]);
    let action = actions::set_favorite(&map, &context(), "view", "page", true).unwrap();
    action.apply(&mut map).unwrap();
    assert_eq!(favorites(&map), ["page", "a", "b"]);
    assert!(actions::is_favorite(&map, "view", "page"));
    map.apply_operations(&action.inverse).unwrap();
    assert_eq!(favorites(&map), ["a", "b"]);
}

#[test]
fn remove_and_undo_restores_the_position() {
    let mut map = map_with(&["a", "page", "b"]);
    let action = actions::set_favorite(&map, &context(), "view", "page", false).unwrap();
    action.apply(&mut map).unwrap();
    assert_eq!(favorites(&map), ["a", "b"]);
    assert!(!actions::is_favorite(&map, "view", "page"));
    map.apply_operations(&action.inverse).unwrap();
    assert_eq!(favorites(&map), ["a", "page", "b"]);
}

#[test]
fn redundant_toggles_and_missing_views_are_refused() {
    let map = map_with(&["page"]);
    assert!(actions::set_favorite(&map, &context(), "view", "page", true).is_err());
    assert!(actions::set_favorite(&map, &context(), "view", "other", false).is_err());
    assert!(actions::set_favorite(&map, &context(), "missing", "page", true).is_err());
    // A view without the key yet (fresh workspace) still accepts the first favorite.
    let mut empty = RecordMap::new();
    empty.insert(Pointer::new("space_view", "view", Some(SPACE.into())), Record::new(json!({ "id": "view" }), None));
    let action = actions::set_favorite(&empty, &context(), "view", "page", true).unwrap();
    action.apply(&mut empty).unwrap();
    assert_eq!(favorites(&empty), ["page"]);
}