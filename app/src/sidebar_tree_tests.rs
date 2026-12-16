use super::*;
use serde_json::json;

/// A record map from a {table: {id: record}} JSON literal.
fn map_json(value: serde_json::Value) -> RecordMap {
    let mut map = RecordMap::new();
    for (table, records) in value.as_object().into_iter().flatten() {
        for (id, record) in records.as_object().into_iter().flatten() {
            map.merge_response(&json!({ table.clone(): { id.clone(): record } }));
        }
    }
    map
}

fn page(id: &str, title: &str, content: &[&str]) -> serde_json::Value {
    json!({ "value": { "value": {
        "id": id, "type": "page", "alive": true, "version": 5,
        "properties": { "title": [[title]] }, "content": content,
    } } })
}

#[test]
fn sections_come_in_favorites_teamspaces_private_order() {
    let records = map_json(json!({
        "block": {
            "fav-1": page("fav-1", "Pinned", &[]),
        },
        "team": {
            "team-1": { "value": { "value": { "id": "team-1", "version": 1, "name": [["Youth"]], "team_pages": ["tp-1"] } } },
        },
        "space_view": {
            "sv": { "value": { "value": {
                "id": "sv", "space_id": "sp", "version": 1,
                "bookmarked_pages": ["fav-1"],
                "joined_teams": ["team-1"],
                "private_pages": ["priv-1"],
            } } },
        }
    }));
    let view = records.space_view("sv").unwrap();
    let sidebar = Sidebar::default();

    let favorites = section_rows(&records, SectionKind::Favorites, Some(&view), &sidebar);
    let teamspaces = section_rows(&records, SectionKind::Teamspaces, Some(&view), &sidebar);
    let private = section_rows(&records, SectionKind::Private, Some(&view), &sidebar);

    assert_eq!(favorites.len(), 1);
    assert_eq!(favorites[0].title, "Pinned");
    // The team header row, unexpanded.
    assert_eq!(teamspaces.len(), 1);
    assert!(teamspaces[0].is_team);
    assert_eq!(teamspaces[0].title, "Youth");
    assert!(teamspaces[0].has_children);
    // priv-1's record is absent: placeholder row.
    assert_eq!(private.len(), 1);
    assert_eq!(private[0].title, "…");
    assert!(private[0].has_children);
    assert!(!private[0].children_known);
    assert!(needs_fetch(&records, "priv-1"));
}

#[test]
fn expanding_a_page_lists_its_children() {
    let records = map_json(json!({
        "block": {
            "home": page("home", "Home", &["child-1", "child-2"]),
            "child-1": page("child-1", "Alpha", &[]),
            "child-2": page("child-2", "Beta", &[]),
        },
        "space_view": {
            "sv": { "value": { "value": {
                "id": "sv", "space_id": "sp", "version": 1,
                "bookmarked_pages": [], "joined_teams": [], "private_pages": ["home"],
            } } },
        }
    }));
    let view = records.space_view("sv").unwrap();

    let mut sidebar = Sidebar::default();
    let collapsed = section_rows(&records, SectionKind::Private, Some(&view), &sidebar);
    assert_eq!(collapsed.len(), 1);
    assert!(collapsed[0].has_children);
    assert!(collapsed[0].children_known);

    assert!(sidebar.toggle("home"));
    let expanded = section_rows(&records, SectionKind::Private, Some(&view), &sidebar);
    assert_eq!(expanded.len(), 3);
    assert_eq!(expanded[1].title, "Alpha");
    assert_eq!(expanded[1].depth, 1);
    assert_eq!(expanded[2].title, "Beta");

    assert!(!sidebar.toggle("home"));
    let collapsed = section_rows(&records, SectionKind::Private, Some(&view), &sidebar);
    assert_eq!(collapsed.len(), 1);
}

#[test]
fn nested_expansion_recurses() {
    let records = map_json(json!({
        "block": {
            "root": page("root", "Root", &["mid"]),
            "mid": page("mid", "Mid", &["leaf"]),
            "leaf": page("leaf", "Leaf", &[]),
        }
    }));
    let mut sidebar = Sidebar::default();
    sidebar.toggle("root");
    sidebar.toggle("mid");
    let rows = subtree(&records, "root", 0, "", &sidebar).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2].title, "Leaf");
    assert_eq!(rows[2].depth, 2);
}

#[test]
fn dead_children_are_hidden() {
    let records = map_json(json!({
        "block": {
            "home": { "value": { "value": {
                "id": "home", "type": "page", "alive": true, "version": 3,
                "properties": { "title": [["Home"]] }, "content": ["alive-1", "dead-1"],
            } } },
            "alive-1": { "value": { "value": {
                "id": "alive-1", "type": "page", "alive": true, "version": 2,
                "properties": { "title": [["There"]] }, "content": [],
            } } },
            "dead-1": { "value": { "value": {
                "id": "dead-1", "type": "page", "alive": false, "version": 2,
                "properties": { "title": [["Gone"]] }, "content": [],
            } } },
        }
    }));
    let mut sidebar = Sidebar::default();
    sidebar.toggle("home");
    let rows = subtree(&records, "home", 0, "", &sidebar).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].title, "There");
}

#[test]
fn pages_without_title_show_new_page_like_notion() {
    let records = map_json(json!({
        "block": { "p": { "value": { "value": { "id": "p", "type": "page", "alive": true, "version": 1, "properties": {}, "content": [] } } } }
    }));
    let rows = subtree(&records, "p", 0, "", &Sidebar::default()).unwrap();
    assert_eq!(rows[0].title, "New page");
}

#[test]
fn placeholder_appears_when_record_missing() {
    let records = RecordMap::new();
    assert!(placeholder(&records, "ghost", 0, "").is_some());
    let loaded = map_json(json!({
        "block": { "ghost": { "value": { "value": { "id": "ghost", "type": "page", "alive": true, "version": 1, "content": [] } } } }
    }));
    assert!(placeholder(&loaded, "ghost", 0, "").is_none());
}

#[test]
fn team_expansion_shows_team_pages() {
    let records = map_json(json!({
        "block": { "tp": page("tp", "Journey", &[]) },
        "team": { "t1": { "value": { "value": { "id": "t1", "version": 1, "name": [["Youth"]], "team_pages": ["tp"] } } } },
        "space_view": { "sv": { "value": { "value": {
            "id": "sv", "space_id": "sp", "version": 1,
            "bookmarked_pages": [], "joined_teams": ["t1"], "private_pages": [],
        } } } }
    }));
    let view = records.space_view("sv").unwrap();

    let mut sidebar = Sidebar::default();
    let collapsed = section_rows(&records, SectionKind::Teamspaces, Some(&view), &sidebar);
    assert_eq!(collapsed.len(), 1);
    assert_eq!(collapsed[0].title, "Youth");

    sidebar.toggle("t1");
    let expanded = section_rows(&records, SectionKind::Teamspaces, Some(&view), &sidebar);
    assert_eq!(expanded.len(), 2);
    assert_eq!(expanded[1].title, "Journey");
    assert_eq!(expanded[1].depth, 1);
}

#[test]
fn linked_and_mentioned_pages_request_missing_records() {
    let block = |id: &str, kind: &str, format: serde_json::Value, properties: serde_json::Value| json!({ "value": { "value": {
        "id": id, "type": kind, "alive": true, "version": 1, "space_id": "sp",
        "content": [], "format": format, "properties": properties,
    } } });
    let records = map_json(json!({ "block": {
        "p": page("p", "Page", &["link", "mention"]),
        "link": block("link", "link_to_page", json!({}), json!({"page_id": [["target-page"]]})),
        "mention": block("mention", "text", json!({}), json!({"title": [["‣", [["p", "mentioned-page"]]]]})),
    } }));
    let missing: Vec<_> = missing_tree_records(&records, "p", false)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert!(missing.contains(&"target-page".to_owned()));
    assert!(missing.contains(&"mentioned-page".to_owned()));
}

#[test]
fn synced_references_request_their_original_and_its_missing_children() {
    let block = |id: &str, kind: &str, content: &[&str], format: serde_json::Value| json!({ "value": { "value": {
        "id": id, "type": kind, "alive": true, "version": 1, "space_id": "sp",
        "content": content, "format": format,
    } } });
    let mut records = map_json(json!({ "block": {
        "p": page("p", "Page", &["ref", "local"]),
        "ref": block("ref", "transclusion_reference", &[], json!({
            "transclusion_reference_pointer": { "table": "block", "id": "orig", "spaceId": "sp" }
        })),
        "local": block("local", "text", &[], json!({})),
    } }));
    assert_eq!(missing_tree_records(&records, "p", false), vec![("orig".to_owned(), Some("sp".to_owned()))]);
    records.merge_response(&json!({ "block": { "orig": block("orig", "transclusion_container", &["a", "b"], json!({})) } }));
    let mut next: Vec<_> = missing_tree_records(&records, "p", false).into_iter().map(|(id, _)| id).collect();
    next.sort();
    assert_eq!(next, vec!["a", "b"]);
    // Missing blocks of the page's own tree are the page load's job, not this one.
    records.merge_response(&json!({ "block": { "p": page("p", "Page", &["ref", "gone"]) } }));
    assert!(!missing_tree_records(&records, "p", false).iter().any(|(id, _)| id == "gone"));
}
